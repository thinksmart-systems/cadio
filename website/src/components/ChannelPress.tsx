import { createEffect, createSignal, For } from 'solid-js'
import * as k from '../lib/iso-kit'
import { dict } from '../i18n'

/**
 * Anatomy Figure 2 — the channel press.
 *
 * Concept: Cadio exposes one closed command registry over four equivalent channels
 * (desktop UI, headless CLI, Unix socket, MCP). The figure is a small pneumatic press with
 * a four-station tool carriage: each station is a channel cartridge, but there is exactly
 * one ram and one workpiece (the Engineering Model). Whichever cartridge is indexed under
 * the ram, the stroke and the stamp it leaves are identical — the readout's digest never
 * changes.
 *
 * World units ≈ px of the real thing; x along the rails, y toward the front, z up.
 */

const WIDTH = 600
const HEIGHT = 390

const PLATE: k.Plan = { x: -150, y: -72, w: 300, d: 144, r: 8 }
const PLATE_H = 12
const FOOT_H = 5

// Elevated rails on end pedestals
const RAIL_Y = [-24, 19] as const
const RAIL_D = 5
const RAIL_Z = 40
const RAIL_H = 4
const PED_X = [-136, 112] as const
const PED_W = 24

// Carriage (moves along x)
const BUSH_Z = RAIL_Z + RAIL_H
const BUSH_H = 5
const CAR_Z = BUSH_Z + BUSH_H
const CAR_H = 5
const CAR_TOP = CAR_Z + CAR_H
const CARRIAGE: k.Plan = { x: -60, y: -30, w: 120, d: 60, r: 4 }
const STATIONS = [-39, -13, 13, 39] as const
const COLLAR_R = 6
const COLLAR_H = 10
const COLLAR_TOP = CAR_TOP + COLLAR_H
const HEAD_Z = COLLAR_TOP + 3 // head rests 3 above the collar (punch return spring)
const HEAD_H = 4
const HEAD_R = 4.4
const PUNCH_TRAVEL = 3

// Fixture and workpiece (the Engineering Model)
const VISE: k.Plan = { x: -30, y: -20, w: 60, d: 40, r: 2.5 }
const VISE_H = 6
const WORK: k.Plan = { x: -16, y: -14, w: 32, d: 28, r: 1.6 }
const WORK_Z = VISE_H
const WORK_H = 14
const WORK_TOP = WORK_Z + WORK_H
const PUNCH_TIP_REST = WORK_TOP + PUNCH_TRAVEL

// Press column, arm, ram and actuator
const COLUMN: k.Plan = { x: -12, y: -66, w: 24, d: 22, r: 2 }
const ARM_Z = 112
const ARM_H = 16
const ARM: k.Plan = { x: -10, y: -60, w: 20, d: 72, r: 3 }
const RAM_R = 3.4
const RAM_REST = HEAD_Z + HEAD_H + 6 // 6 units of free travel before contact
const RAM_STROKE = 6 + PUNCH_TRAVEL
const ACT_Z = ARM_Z + ARM_H
const ACT_H = 24

const P = k.fitProjection(
  [
    ...k.boxCorners(PLATE, -PLATE_H - FOOT_H, 0),
    [0, 0, ACT_Z + ACT_H + 6],
    [COLUMN.x, COLUMN.y, ACT_Z + 4],
  ],
  WIDTH,
  HEIGHT,
  { pad: 22, azimuth: 62, elevation: 28 },
)

const at = (pt: k.Point3) => k.iso(pt, P)
const S = (paths: k.SolidPaths, style?: k.SolidStyle) => k.solidSvg(paths, style)
const L = (d: string, style?: k.LineStyle) => k.lineSvg(d, style)
const D = (pts: k.Flat[], style?: Parameters<typeof k.dotsSvg>[1]) => k.dotsSvg(pts, style)
const depth2 = (p: [number, number], z = 0) => k.depthOf([p[0], p[1], z], P)
const byDepth = <T extends [number, number]>(pts: T[]) => [...pts].sort((a, b) => depth2(a) - depth2(b))
const f1 = (v: number) => v.toFixed(1)

/** Clip for a vertical rod that rises out of a visible top face at height z. */
function clipAbove(id: string, cx: number, cy: number, z: number, r: number) {
  const c = at([cx, cy, z])
  const big = 2000
  const half = `M${-big},${-big}H${big}V${f1(c[1])}H${-big}Z`
  const ell = k.ring(cx, cy, r, z, P, 28)
  return `<clipPath id="${id}" clipPathUnits="userSpaceOnUse"><path d="${half}${ell}"/></clipPath>`
}

function buildBase(): string {
  const out: string[] = []
  out.push(`<path class="iso-halo" d="${k.haloOf(PLATE, -PLATE_H - FOOT_H, PLATE_H, P)}"/>`)
  for (const [x, y] of byDepth(k.corners(PLATE, 22))) {
    out.push(S(k.cylinder(x, y, 7, -PLATE_H - FOOT_H, 1.6, P, 28), { tone: 'lo' }))
    out.push(S(k.cylinder(x, y, 5.4, -PLATE_H - FOOT_H + 1.6, FOOT_H - 1.6, P, 28), { tone: 'mid' }))
  }
  out.push(S(k.slabOf(PLATE, -PLATE_H, PLATE_H, P, 8, 1.6), { tone: 'mid' }))
  out.push(L(k.planOutline(k.insetPlan(PLATE, 5), 0, P), { tone: 'lo' }))
  const screws = k.corners(PLATE, 10)
  out.push(L(screws.map(([x, y]) => k.ring(x, y, 2.2, 0, P, 16)).join(''), { tone: 'lo' }))
  out.push(D(screws.map(([x, y]) => at([x, y, 0])), { size: 0.5 }))

  // Front ruler strip (travel scale of the carriage)
  const strip: k.Plan = { x: -120, y: PLATE.y + PLATE.d - 15, w: 240, d: 7, r: 1 }
  out.push(S(k.slabOf(strip, 0, 0.6, P, 3), { tone: 'lo', crease: 'none' }))
  const t = k.topTicks(strip.x + 4, strip.x + strip.w - 4, 4, 5, strip.y + 0.8, 0.6, [2, 3.6], P)
  out.push(L(t.minor, { tone: 'lo' }), L(t.major, { tone: 'mid' }))
  out.push(D([at([strip.x + 2, strip.y + 3.5, 0.6]), at([strip.x + strip.w - 2, strip.y + 3.5, 0.6])], { size: 0.45 }))

  // Label plate, rear right
  const label: k.Plan = { x: 70, y: PLATE.y + 8, w: 46, d: 12, r: 1 }
  out.push(S(k.slabOf(label, 0, 0.8, P, 4), { tone: 'lo', crease: 'none' }))
  out.push(L(k.planOutline(k.insetPlan(label, 1.6), 0.8, P), { tone: 'faint' }))
  out.push(
    L(
      [
        k.lineOnTop([label.x + 5, label.y + 4], [label.x + 26, label.y + 4], 0.8, P),
        k.lineOnTop([label.x + 5, label.y + 6.4], [label.x + 38, label.y + 6.4], 0.8, P),
        k.lineOnTop([label.x + 5, label.y + 8.8], [label.x + 19, label.y + 8.8], 0.8, P),
      ].join(''),
      { tone: 'lo', free: true },
    ),
  )
  out.push(D([at([label.x + 2.4, label.y + 6, 0.8]), at([label.x + label.w - 2.4, label.y + 6, 0.8])], { size: 0.4 }))

  // Press column with foot flange and two gussets
  const foot = k.insetPlan(COLUMN, -4)
  out.push(S(k.slabOf(foot, 0, 4, P, 4, 0.6), { tone: 'mid' }))
  out.push(D(k.corners(foot, 3).map(([x, y]) => at([x, y, 4])), { size: 0.45 }))
  out.push(S(k.slabOf(COLUMN, 4, ARM_Z - 4, P, 4, 0.8), { tone: 'mid', inner: L(k.sideSeam(COLUMN, 60, P, 4), { tone: 'faint' }) }))
  for (const gx of [-16, 12]) {
    out.push(S(k.slabOf({ x: gx, y: COLUMN.y + 4, w: 4, d: 14, r: 0.6 }, 4, 14, P, 2, 0.3), { tone: 'mid' }))
  }

  // End pedestals carrying both rails
  for (const px of byDepth(PED_X.map((x) => [x, 0] as [number, number])).map(([x]) => x)) {
    const ped: k.Plan = { x: px, y: RAIL_Y[0] - 6, w: PED_W, d: RAIL_Y[1] - RAIL_Y[0] + RAIL_D + 12, r: 2 }
    out.push(S(k.slabOf(k.insetPlan(ped, -2.5), 0, 3, P, 4, 0.5), { tone: 'mid' }))
    out.push(S(k.slabOf(ped, 3, RAIL_Z - 3, P, 4, 0.8), { tone: 'mid', inner: L(k.sideSeam(ped, 14, P, 4), { tone: 'faint' }) }))
    out.push(D(k.corners(ped, 3.2).map(([x, y]) => at([x, y, RAIL_Z])), { size: 0.45 }))
  }
  return out.join('')
}

function railSvg(y: number): string {
  const out: string[] = []
  const rail: k.Plan = { x: PED_X[0] + 4, y, w: PED_X[1] + PED_W - 4 - (PED_X[0] + 4), d: RAIL_D, r: 1 }
  out.push(S(k.slabOf(rail, RAIL_Z, RAIL_H, P, 3, 0.4), { tone: 'mid' }))
  // end stops
  for (const sx of [rail.x + 2, rail.x + rail.w - 7]) {
    out.push(S(k.slabOf({ x: sx, y: y - 1.5, w: 5, d: RAIL_D + 3, r: 1 }, RAIL_Z + RAIL_H, 4, P, 3, 0.4), { tone: 'mid' }))
    out.push(D([at([sx + 2.5, y + RAIL_D / 2, RAIL_Z + RAIL_H + 4])], { size: 0.42 }))
  }
  return out.join('')
}

function buildFixture(): { back: string; work: string; front: string } {
  const back: string[] = []
  back.push(S(k.slabOf(VISE, 0, VISE_H, P, 4, 0.6), { tone: 'mid' }))
  back.push(D(k.corners(VISE, 3).map(([x, y]) => at([x, y, VISE_H])), { size: 0.45 }))
  const jaws = byDepth([
    [-23, 0],
    [17, 0],
  ] as [number, number][])
  const jaw = (x: number) => S(k.slabOf({ x, y: -15, w: 6, d: 30, r: 1 }, VISE_H, 11, P, 3, 0.5), { tone: 'mid' })
  back.push(jaw(jaws[0][0]))
  const work = S(k.slabOf(WORK, WORK_Z, WORK_H, P, 4, 0.8), {
    tone: 'hi',
    crease: 'lo',
    inner: L(k.sideSeam(WORK, WORK_Z + 4, P, 4), { tone: 'faint' }),
  })
  const front: string[] = [jaw(jaws[1][0])]
  // Vise lead-screw knob on the near jaw side
  const nearX = jaws[1][0] + 6
  front.push(S(k.slabOf({ x: nearX, y: -2, w: 4, d: 4, r: 1 }, VISE_H + 3, 4, P, 2), { tone: 'mid', crease: 'none' }))
  const kx = nearX + 4 + 3.2
  front.push(S(k.cylinder(kx, 0, 3.2, VISE_H + 1.5, 7, P, 22), { tone: 'mid' }))
  front.push(L(k.knurl(kx, 0, 3.2, VISE_H + 1.5, VISE_H + 8.5, 18, P), { tone: 'lo' }))
  return { back: back.join(''), work, front: front.join('') }
}

/** Punch shanks below the carriage, drawn before the plate hides their tops. */
function buildPunchLow(i: number): string {
  const x = STATIONS[i]
  const out: string[] = []
  out.push(S(k.cylinder(x, 0, 1.9, PUNCH_TIP_REST + 2.6, CAR_TOP - (PUNCH_TIP_REST + 2.6), P, 18), { tone: 'mid', crease: 'none' }))
  out.push(S(k.cylinder(x, 0, 1.1, PUNCH_TIP_REST, 2.6, P, 14), { tone: 'hi', crease: 'none' }))
  return out.join('')
}

function buildCarriageBody(): string {
  const out: string[] = []
  const bushings: [number, number][] = []
  for (const bx of [-50, 38]) for (const y of RAIL_Y) bushings.push([bx, y])
  for (const [bx, y] of byDepth(bushings)) {
    const b: k.Plan = { x: bx, y: y - 3, w: 12, d: RAIL_D + 6, r: 1.2 }
    out.push(S(k.slabOf(b, BUSH_Z, BUSH_H, P, 3, 0.4), { tone: 'mid' }))
  }
  out.push(S(k.slabOf(CARRIAGE, CAR_Z, CAR_H, P, 6, 0.8), { tone: 'mid', inner: L(k.sideSeam(CARRIAGE, CAR_Z + 2, P, 6), { tone: 'faint' }) }))
  out.push(L(k.planOutline(k.insetPlan(CARRIAGE, 4), CAR_TOP, P, 6), { tone: 'faint' }))
  out.push(D(k.corners(CARRIAGE, 7).map(([x, y]) => at([x, y, CAR_TOP])), { size: 0.5 }))
  // Station index pips (1–4) in front of each cartridge
  const pips: k.Flat[] = []
  STATIONS.forEach((x, i) => {
    for (let n = 0; n <= i; n++) pips.push(at([x - (i * 2.6) / 2 + n * 2.6, 15, CAR_TOP]))
  })
  out.push(D(pips, { size: 0.55, tone: 'hi' }))
  // Rear rivet row
  out.push(D(Array.from({ length: 12 }, (_, n) => at([CARRIAGE.x + 8 + n * 9.5, CARRIAGE.y + 2.4, CAR_TOP])), { size: 0.4, tone: 'lo' }))
  return out.join('')
}

function buildCarriageFront(): string {
  // Handle: neck slab on the front face plus a knurled grip
  const out: string[] = []
  out.push(S(k.slabOf({ x: -6, y: CARRIAGE.y + CARRIAGE.d, w: 12, d: 4, r: 1 }, CAR_Z + 0.8, 3.4, P, 3), { tone: 'mid', crease: 'none' }))
  for (const hx of [-9, 9]) out.push(S(k.cylinder(hx, CARRIAGE.y + CARRIAGE.d + 6, 2.4, CAR_Z - 0.6, 6.2, P, 18), { tone: 'mid' }))
  out.push(S(k.slabOf({ x: -11, y: CARRIAGE.y + CARRIAGE.d + 4, w: 22, d: 4, r: 1.8 }, CAR_Z + 5.6, 3, P, 4, 0.4), { tone: 'mid' }))
  return out.join('')
}

function buildCollar(i: number): string {
  const x = STATIONS[i]
  const out: string[] = []
  out.push(S(k.cylinder(x, 0, COLLAR_R + 1.6, CAR_TOP, 2, P, 32, 0.4), { tone: 'mid' }))
  out.push(S(k.cylinder(x, 0, COLLAR_R, CAR_TOP + 2, COLLAR_H - 2, P, 32, 0.6), { tone: 'mid', inner: L(k.sideArc(x, 0, COLLAR_R, CAR_TOP + 6, P, 20), { tone: 'faint' }) }))
  out.push(L(k.ring(x, 0, COLLAR_R - 1.8, COLLAR_TOP, P, 28), { tone: 'lo' }))
  return out.join('')
}

function buildShank(i: number): string {
  return S(k.cylinder(STATIONS[i], 0, 1.8, COLLAR_TOP - 4, HEAD_Z - COLLAR_TOP + 4.5, P, 16), { tone: 'mid', crease: 'none' })
}

function buildHead(i: number, lit: boolean): string {
  const x = STATIONS[i]
  const out: string[] = []
  out.push(S(k.cylinder(x, 0, HEAD_R, HEAD_Z, HEAD_H, P, 28, 0.6), { tone: 'hi', lit }))
  out.push(L(k.ring(x, 0, 1.6, HEAD_Z + HEAD_H, P, 16), { tone: lit ? 'lit' : 'lo' }))
  return out.join('')
}

function buildRam(): string {
  const out: string[] = []
  out.push(S(k.cylinder(0, 0, RAM_R, RAM_REST, ARM_Z + ARM_H - 4 - RAM_REST, P, 24), { tone: 'hi', crease: 'none' }))
  out.push(S(k.cylinder(0, 0, RAM_R + 1.4, RAM_REST, 3, P, 24, 0.4), { tone: 'hi' }))
  out.push(L(k.sideArc(0, 0, RAM_R, RAM_REST + 14, P, 16), { tone: 'faint' }))
  return out.join('')
}

function buildArm(): string {
  const out: string[] = []
  out.push(S(k.slabOf(ARM, ARM_Z, ARM_H, P, 4, 1), { tone: 'mid', inner: L(k.sideSeam(ARM, ARM_Z + 5, P, 4), { tone: 'faint' }) }))
  out.push(L(k.planOutline(k.insetPlan(ARM, 3), ARM_Z + ARM_H, P, 4), { tone: 'faint' }))
  out.push(D(k.corners(ARM, 4).map(([x, y]) => at([x, y, ARM_Z + ARM_H])), { size: 0.45 }))
  // Guide bushing under the arm face would be hidden; the engraved label rides the arm's side
  out.push(k.faceTextSvg(k.sideMatrix([ARM.x + ARM.w, ARM.y + 20], ARM_Z + ARM_H - 6.2, P, 'right'), '264 CMD', { size: 4.2, tone: 'lo' }))
  // Pneumatic actuator on the arm
  out.push(S(k.cylinder(0, 0, 11, ACT_Z, 3, P, 36, 0.5), { tone: 'mid' }))
  out.push(S(k.cylinder(0, 0, 9, ACT_Z + 3, ACT_H - 6, P, 36, 0.6), { tone: 'mid', inner: L([k.sideArc(0, 0, 9, ACT_Z + 9, P, 24), k.sideArc(0, 0, 9, ACT_Z + 15, P, 24)].join(''), { tone: 'faint' }) }))
  out.push(S(k.cylinder(0, 0, 11, ACT_Z + ACT_H - 3, 3, P, 36, 0.5), { tone: 'mid' }))
  const capBolts = k.circleRing(0, 0, 9, 8)
  out.push(D(capBolts.map(([x, y]) => at([x, y, ACT_Z + ACT_H])), { size: 0.45, tone: 'mid' }))
  out.push(S(k.cylinder(0, 0, 3, ACT_Z + ACT_H, 3, P, 18), { tone: 'mid' }))
  // Air fitting on the actuator's front flank
  out.push(S(k.cylinder(7.2, 7.2, 2, ACT_Z + 10, 5, P, 16), { tone: 'mid' }))
  out.push(L(k.knurl(7.2, 7.2, 2, ACT_Z + 10, ACT_Z + 15, 10, P, 0.6), { tone: 'lo' }))
  return out.join('')
}

const BASE_SVG = buildBase()
const BACK_RAIL_SVG = railSvg(RAIL_Y[0])
const FRONT_RAIL_SVG = railSvg(RAIL_Y[1])
const FIXTURE = buildFixture()
const DATUM_SVG = L(k.lineOnTop([0, RAIL_Y[1] + 0.6], [0, RAIL_Y[1] + RAIL_D - 0.6], RAIL_Z + RAIL_H, P), { tone: 'hi' })
const CARRIAGE_BODY_SVG = buildCarriageBody()
const CARRIAGE_FRONT_SVG = buildCarriageFront()
const RAM_SVG = buildRam()
const ARM_SVG = buildArm()
const STAMP_SVG = [
  L(k.ring(0, 0, 2.2, WORK_TOP, P, 20), { tone: 'lit' }),
  L(k.ring(0, 0, 4.2, WORK_TOP, P, 28), { tone: 'mid' }),
].join('')

// Stations in painter's order (far → near)
const STATION_ORDER = [0, 1, 2, 3].sort((a, b) => depth2([STATIONS[a], 0]) - depth2([STATIONS[b], 0]))
const PUNCH_LOW = STATIONS.map((_, i) => buildPunchLow(i))
const COLLARS = STATIONS.map((_, i) => buildCollar(i))
const SHANKS = STATIONS.map((_, i) => buildShank(i))
const HEADS = STATIONS.map((_, i) => ({ dim: buildHead(i, false), lit: buildHead(i, true) }))
const CLIPS = STATIONS.map((x, i) => clipAbove(`cp-head-${i}`, x, 0, COLLAR_TOP, 1.8)).join('')

export type ChannelId = 'ui' | 'cli' | 'socket' | 'mcp'
export const CHANNELS: ChannelId[] = ['ui', 'cli', 'socket', 'mcp']
const DIGEST = 'sha256:9f4a…c21e'

const easeInOut = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2)

export function ChannelPress() {
  const [selected, setSelected] = createSignal(0)
  const [stamped, setStamped] = createSignal<number | null>(null)
  let svgEl: SVGSVGElement | undefined
  let carriageLow: SVGGElement | undefined
  let carriageHigh: SVGGElement | undefined
  let ramG: SVGGElement | undefined
  let stampG: SVGGElement | undefined
  const headLit: (SVGGElement | undefined)[] = []
  const headDim: (SVGGElement | undefined)[] = []

  let userPicked = false
  let pick: ((i: number) => void) | undefined

  const choose = (i: number) => {
    userPicked = true
    pick?.(i)
  }

  createEffect(
    () => selected(),
    (sel) => {
      headLit.forEach((g, i) => g?.setAttribute('visibility', i === sel ? 'visible' : 'hidden'))
      headDim.forEach((g, i) => g?.setAttribute('visibility', i === sel ? 'hidden' : 'visible'))
    },
  )

  createEffect(
    () => undefined,
    () => {
      if (typeof window === 'undefined' || !svgEl) return
      const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches

      let carX = -STATIONS[0]
      let target = 0
      let phase: 'index' | 'press' | 'dwell' = 'index'
      let phaseT = 0
      let dwellLeft = 0
      let visible = false
      let rafId = 0
      let lastT = 0
      const movers = STATIONS.map((_, i) => Array.from(svgEl!.querySelectorAll<SVGGElement>(`[data-move="${i}"]`)))

      const pose = (ram: number) => {
        const tCar = k.translateAlong(P, [carX, 0, 0])
        carriageLow?.setAttribute('transform', tCar)
        carriageHigh?.setAttribute('transform', tCar)
        ramG?.setAttribute('transform', k.translateAlong(P, [0, 0, -ram]))
        const punch = Math.max(0, ram - (RAM_STROKE - PUNCH_TRAVEL))
        const tp = punch > 0 ? k.translateAlong(P, [0, 0, -punch]) : ''
        movers.forEach((list, i) => {
          const v = i === target ? tp : ''
          for (const g of list) if (g.getAttribute('transform') !== v) g.setAttribute('transform', v)
        })
        return punch
      }

      pick = (i: number) => {
        target = i
        setSelected(i)
        setStamped(null)
        phase = 'index'
        phaseT = 0
        if (stampG) stampG.setAttribute('visibility', 'hidden')
        if (reduced) {
          carX = -STATIONS[i]
          pose(0)
          if (stampG) stampG.setAttribute('visibility', 'visible')
          setStamped(i)
          return
        }
        wake()
      }

      const frame = (now: number) => {
        rafId = 0
        const dt = lastT ? Math.min(0.05, (now - lastT) / 1000) : 1 / 60
        lastT = now
        let ram = 0
        if (phase === 'index') {
          const goal = -STATIONS[target]
          carX += (goal - carX) * (1 - Math.exp(-dt * 5.5))
          if (Math.abs(goal - carX) < 0.05) {
            carX = goal
            phase = 'press'
            phaseT = 0
          }
        } else if (phase === 'press') {
          phaseT += dt
          const T = 1.05 // down 0.4 s, hold 0.25 s, up 0.4 s
          const t = phaseT
          ram = t < 0.4 ? easeInOut(t / 0.4) : t < 0.65 ? 1 : t < T ? 1 - easeInOut((t - 0.65) / 0.4) : 0
          ram *= RAM_STROKE
          if (t >= 0.4 && stamped() !== target) {
            setStamped(target)
            stampG?.setAttribute('visibility', 'visible')
          }
          if (t >= T) {
            phase = 'dwell'
            dwellLeft = userPicked ? Infinity : 1.8
          }
        } else {
          dwellLeft -= dt
          if (dwellLeft <= 0) {
            target = (target + 1) % STATIONS.length
            setSelected(target)
            setStamped(null)
            stampG?.setAttribute('visibility', 'hidden')
            phase = 'index'
          }
        }
        pose(ram)
        const idle = phase === 'dwell' && dwellLeft === Infinity
        if (visible && !idle) rafId = requestAnimationFrame(frame)
        else lastT = 0
      }

      const wake = () => {
        if (!rafId && visible) rafId = requestAnimationFrame(frame)
      }

      pose(0)
      if (reduced) {
        if (stampG) stampG.setAttribute('visibility', 'visible')
        setStamped(0)
      }

      const io = new IntersectionObserver(
        ([entry]) => {
          visible = entry.isIntersecting
          if (visible && !reduced) wake()
        },
        { threshold: 0.15 },
      )
      io.observe(svgEl)

      return () => {
        io.disconnect()
        if (rafId) cancelAnimationFrame(rafId)
        pick = undefined
      }
    },
  )

  const t = () => dict().channels.figure
  const readout = () => {
    const name = t().names[selected()]
    return stamped() === selected() ? `${name} → ${DIGEST}` : `${name} · ${t().indexing}`
  }

  return (
    <figure class="iso rig-card channel-card">
      <div class="rig-meta-top">
        <span class="rig-fig">{t().fig}</span>
        <span class="rig-title">{t().title}</span>
      </div>

      <div class="rig-stage">
        <svg ref={svgEl} class="iso-svg rig-svg" viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="img" aria-label={t().aria}>
          <defs innerHTML={CLIPS} />
          <g innerHTML={BASE_SVG} />
          <g innerHTML={BACK_RAIL_SVG} />
          <g innerHTML={FIXTURE.back} />
          <g innerHTML={FIXTURE.work} />
          <g ref={stampG} visibility="hidden" innerHTML={STAMP_SVG} />
          <g innerHTML={FIXTURE.front} />
          <g ref={carriageLow}>
            <For each={STATION_ORDER}>{(i) => <g data-move={i} innerHTML={PUNCH_LOW[i]} />}</For>
          </g>
          <g innerHTML={FRONT_RAIL_SVG} />
          <g innerHTML={DATUM_SVG} />
          <g ref={carriageHigh}>
            <g innerHTML={CARRIAGE_BODY_SVG} />
            <For each={STATION_ORDER}>
              {(i) => (
                <>
                  <g innerHTML={COLLARS[i]} />
                  <g clip-path={`url(#cp-head-${i})`}>
                    <g data-move={i} innerHTML={SHANKS[i]} />
                  </g>
                  <g data-move={i}>
                    <g ref={(el) => (headDim[i] = el)} innerHTML={HEADS[i].dim} visibility={i === 0 ? 'hidden' : 'visible'} />
                    <g ref={(el) => (headLit[i] = el)} innerHTML={HEADS[i].lit} visibility={i === 0 ? 'visible' : 'hidden'} />
                  </g>
                </>
              )}
            </For>
            <g innerHTML={CARRIAGE_FRONT_SVG} />
          </g>
          <g ref={ramG} innerHTML={RAM_SVG} />
          <g innerHTML={ARM_SVG} />
        </svg>
      </div>

      <div class="channel-picker" role="radiogroup" aria-label={t().pickerLabel}>
        <For each={CHANNELS}>
          {(_, i) => (
            <button
              type="button"
              role="radio"
              class="channel-chip"
              aria-checked={selected() === i() ? "true" : "false"}
              onClick={() => choose(i())}
            >
              <span class="channel-pips" aria-hidden="true">
                {'•'.repeat(i() + 1)}
              </span>
              {t().names[i()]}
            </button>
          )}
        </For>
      </div>

      <figcaption class="rig-meta-bottom">
        <span class="rig-hint">{t().hint}</span>
        <span class={`rig-readout tabular${stamped() === selected() ? ' status-pass' : ''}`}>
          {readout()}
        </span>
      </figcaption>
    </figure>
  )
}
