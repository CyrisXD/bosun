// The Bosun bot face, ported from packages/ui BotFace.vue to plain DOM so the page ships no
// framework. Same pose model: each state is a set of numbers and the face eases between them.
// Extra for this page: the eyes follow the pointer, or a point the page gives it.

const BASE = {
  lx: 34, ly: 47, rx: 66, ry: 47, lw: 6.5, lh: 7.5, rw: 6.5, rh: 7.5, lsol: 1, rsol: 1, larc: 0, rarc: 0,
  lb: 3.5, rb: 3.5, llid: 0, rlid: 0, llA: 0, rlA: 0, lrot: 0, rrot: 0, gx: 0, gy: 0, mx: 50, my: 65,
  mw: 6, mc: 2.2, mo: 0, mt: 0,
}
const PRESET = {
  idle: {},
  listening: { lw: 7, lh: 8.2, rw: 7, rh: 8.2, mc: 2.8 },
  thinking: { lw: 5, lh: 5.6, ly: 45, gx: 3, gy: -3.5, mw: 5, mc: -1, mt: 1.4, mx: 52 },
  working: { lw: 7.2, lh: 6, rw: 7.2, rh: 6, llid: 0.45, rlid: 0.45, llA: 14, rlA: 14, mw: 4, mc: 0 },
  coding: { lw: 7, lh: 7.6, rw: 7, rh: 7.6, gy: 1.2, mw: 6, mc: 1.6, mo: 2.6 },
  success: { lsol: 0, rsol: 0, larc: 1, rarc: 1, lb: 4, rb: 4, mw: 7, mc: 3.6 },
  error: { lw: 7.6, lh: 8.2, rw: 7.6, rh: 8.2, mw: 3.6, mc: -1.4, mo: 3.2, my: 66 },
  confused: { lw: 5.6, lh: 6.6, ly: 45, rw: 6.6, rh: 7, rlid: 0.36, rlA: -14, lrot: -8, mw: 5, mc: -1.6, mt: -1.6 },
  celebrating: { lsol: 0, rsol: 0, larc: 1, rarc: 1, lb: 4.6, rb: 4.6, mw: 8.5, mc: 2, mo: 6.5, my: 62 },
}
const OVERLAY = { listening: 'waves', thinking: 'spin', working: 'brackets', coding: 'code', success: 'tick', error: 'bang', confused: 'quest', celebrating: 'spark' }
const KEYS = ['waves', 'spin', 'brackets', 'code', 'tick', 'bang', 'quest', 'spark']
const CALM = ['idle', 'listening', 'coding']
const CYAN = [68, 227, 255]
const GREEN = [92, 242, 166]
const ORANGE = [255, 161, 61]
const AMBER = [255, 197, 61]
const SPARKS = [[20, 22, 1], [82, 20, 1.2], [14, 62, 0.8], [86, 64, 0.9]]
const NS = 'http://www.w3.org/2000/svg'

const target = (s) => ({ ...BASE, ...(PRESET[s] ?? {}) })
const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t)
const rgb = (c) => `rgb(${c.map(Math.round).join(',')})`
const f2 = (n) => n.toFixed(2)
const clipPts = (cx, cy, h, lid, a, side) => {
  const y0 = cy - h - 3 + (2 * h + 3) * lid
  const k = Math.tan((a * Math.PI) / 180) * side
  return `${cx - 14},${f2(y0 + k * -14)} ${cx + 14},${f2(y0 + k * 14)} ${cx + 14},${cy + 20} ${cx - 14},${cy + 20}`
}

const SVG = `
<defs>
  <linearGradient id="ft" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1d2732"/><stop offset="1" stop-color="#0c1117"/></linearGradient>
  <radialGradient id="fr" cx=".5" cy=".5" r=".55"><stop offset="0" data-c stop-opacity=".2"/><stop offset="1" data-c stop-opacity="0"/></radialGradient>
  <filter id="fg" x="-40%" y="-40%" width="180%" height="180%" color-interpolation-filters="sRGB">
    <feGaussianBlur in="SourceAlpha" stdDeviation="2.4" result="b"/><feGaussianBlur in="SourceAlpha" stdDeviation="6" result="w"/>
    <feFlood data-f/><feComposite in2="b" operator="in" result="g"/><feFlood data-f flood-opacity=".55"/><feComposite in2="w" operator="in" result="h"/>
    <feMerge><feMergeNode in="h"/><feMergeNode in="g"/><feMergeNode in="g"/><feMergeNode in="SourceGraphic"/></feMerge>
  </filter>
  <clipPath id="fcl"><polygon data-k="cl"/></clipPath>
  <clipPath id="fcr"><polygon data-k="cr"/></clipPath>
</defs>
<rect x="4" y="4" width="92" height="92" rx="27" fill="url(#ft)"/>
<rect x="4" y="4" width="92" height="92" rx="27" fill="url(#fr)"/>
<path d="M30 9.5H70" fill="none" stroke="#fff" stroke-opacity=".07" stroke-width="1" stroke-linecap="round"/>
<rect x="4.5" y="4.5" width="91" height="91" rx="26.5" fill="none" stroke="#fff" stroke-opacity=".06"/>
<g filter="url(#fg)" data-k="root">
  <g clip-path="url(#fcl)"><ellipse data-k="le" data-core/></g>
  <g clip-path="url(#fcr)"><ellipse data-k="re" data-core/></g>
  <g fill="none" data-stroke stroke-width="3.6" stroke-linecap="round"><path data-k="la"/><path data-k="ra"/></g>
  <path data-k="mouth" data-stroke data-core stroke-width="3" stroke-linejoin="round" stroke-linecap="round"/>
  <g data-stroke fill="none" stroke-linecap="round" stroke-width="2.4">
    <g data-k="waves1"><path d="M16 39q-5 8 0 16"/><path d="M84 39q5 8 0 16"/></g>
    <g data-k="waves2"><path d="M10 35q-7 12 0 24"/><path d="M90 35q7 12 0 24"/></g>
    <g data-k="spin" stroke="none" data-core>${Array.from({ length: 8 }, (_, j) => {
      const i = j + 1
      return `<circle cx="${f2(79 + 6 * Math.cos(i * 0.785))}" cy="${f2(21 + 6 * Math.sin(i * 0.785))}" r="${f2(0.6 + i * 0.16)}" opacity="${i / 8}"/>`
    }).join('')}</g>
    <g data-k="brackets" stroke-width="2"><path d="M22 38q-4 0-4 4v2q0 3-3 3q3 0 3 3v2q0 4 4 4"/><path d="M78 38q4 0 4 4v2q0 3 3 3q-3 0-3 3v2q0 4-4 4"/></g>
    <g data-k="code" stroke-width="2"><path d="M20 19l-4 4 4 4M28 19l4 4-4 4M25.5 18l-3 10"/><path data-k="t0"/><path data-k="t1"/><path data-k="t2"/><path data-k="t3"/></g>
    <path data-k="tick" d="M73 20l5 5 10-11" stroke-width="3" pathLength="1" stroke-dasharray="1"/>
    <g data-k="bang" stroke="none" data-core><rect x="79" y="12" width="4" height="12" rx="2"/><circle cx="81" cy="28.5" r="2.2"/></g>
    <text data-k="quest" x="76" y="27" font-size="17" font-weight="700" font-family="system-ui,sans-serif" stroke="none" data-core>?</text>
    <g data-k="spark" stroke="none" data-core>${SPARKS.map(() => '<path d="M0-5Q1-1 5 0Q1 1 0 5Q-1 1-5 0Q-1-1 0-5Z"/>').join('')}</g>
  </g>
</g>`

export function createFace(svg, { reduced = false } = {}) {
  svg.setAttribute('viewBox', '0 0 100 100')
  svg.innerHTML = SVG
  const el = Object.fromEntries([...svg.querySelectorAll('[data-k]')].map((n) => [n.dataset.k, n]))
  const cores = [...svg.querySelectorAll('[data-core]')]
  const strokes = [...svg.querySelectorAll('[data-stroke]')]
  const glows = [...svg.querySelectorAll('[data-f]')]
  const halos = [...svg.querySelectorAll('[data-c]')]
  const sparks = [...el.spark.children]
  const host = svg.parentElement ?? svg

  let state = 'idle'
  const cur = target(state)
  let col = CYAN.slice()
  const ov = Object.fromEntries(KEYS.map((k) => [k, 0]))
  let now = 0
  let enteredAt = 0
  let blinkAt = 1.2
  let blinkT = -1
  let glanceAt = 1
  let glance = [0, 0]
  let gaze = [0, 0]
  let look = null // a point to look at, in face units, set by the page
  let last = 0

  function draw(dt, t) {
    const frozen = reduced
    const k = frozen ? 1 : 1 - Math.exp(-dt * 11)
    const tg = target(state)
    for (const p in tg) cur[p] += (tg[p] - cur[p]) * k
    for (const o of KEYS) ov[o] += ((OVERLAY[state] === o ? 1 : 0) - ov[o]) * (frozen ? 1 : 1 - Math.exp(-dt * 9))
    const want = state === 'error' ? ORANGE : state === 'confused' ? AMBER : state === 'success' || state === 'celebrating' ? GREEN : CYAN
    col = mix(col, want, frozen ? 1 : 1 - Math.exp(-dt * 4))
    const since = t - enteredAt

    let bk = 1
    if (!frozen) {
      if (t > blinkAt && blinkT < 0) blinkT = 0
      if (blinkT >= 0) {
        blinkT += dt
        bk = 1 - Math.sin(Math.min(1, blinkT / 0.16) * Math.PI) * 0.92
        if (blinkT > 0.16) {
          blinkT = -1
          blinkAt = t + (Math.random() < 0.2 ? 0.18 : 2.2 + Math.random() * 4)
        }
      }
    }
    if (look && CALM.includes(state)) glance = look
    else if (!frozen && CALM.includes(state) && t > glanceAt) {
      glance = Math.random() < 0.45 ? [0, 0] : [(Math.random() * 2 - 1) * 2.6, (Math.random() * 2 - 1) * 1.4]
      glanceAt = t + 1.2 + Math.random() * 2.8
    }
    if (!CALM.includes(state)) glance = [0, 0]
    const gk = frozen ? 1 : 1 - Math.exp(-dt * (look ? 10 : 7))
    gaze = [gaze[0] + (glance[0] - gaze[0]) * gk, gaze[1] + (glance[1] - gaze[1]) * gk]
    let dx = gaze[0]
    let dy = gaze[1]
    let bob = 0
    if (!frozen) {
      if (state === 'working') dx += Math.sin(t * 2.4) * 2
      if (state === 'thinking') {
        dx += Math.sin(t * 0.9) * 0.8
        dy += Math.cos(t * 0.7) * 0.6
      }
      if (state === 'error') dx += Math.sin(since * 42) * 2.2 * Math.exp(-since * 4)
      if (state === 'confused') dx += Math.sin(since * 30) * 1.2 * Math.exp(-since * 5)
      if (state === 'celebrating') bob = -Math.abs(Math.sin(t * 5.5)) * 2.4
      if (state === 'listening') bob = Math.sin(t * 2) * 0.5
    }
    const c = cur
    const L = [c.lx + c.gx + dx, c.ly + c.gy + dy + bob]
    const R = [c.rx + c.gx + dx, c.ry + c.gy + dy + bob]
    const arc = (p, w, b) => `M${f2(p[0] - w)} ${f2(p[1] + 1)}Q${f2(p[0])} ${f2(p[1] + 1 - 2 * b)} ${f2(p[0] + w)} ${f2(p[1] + 1)}`
    const mx = c.mx + dx * 0.35
    const my = c.my + bob + dy * 0.3
    const x1 = mx - c.mw
    const x2 = mx + c.mw
    const y1 = my - c.mt
    const y2 = my + c.mt

    const cc = rgb(col)
    const core = rgb(mix(col, [255, 255, 255], 0.42))
    for (const n of glows) n.setAttribute('flood-color', cc)
    for (const n of halos) n.setAttribute('stop-color', cc)
    for (const n of cores) n.setAttribute('fill', core)
    for (const n of strokes) n.setAttribute('stroke', core)
    host.style.setProperty('--glow', cc)

    el.cl.setAttribute('points', clipPts(L[0], L[1], c.lh, c.llid, c.llA, 1))
    el.cr.setAttribute('points', clipPts(R[0], R[1], c.rh, c.rlid, c.rlA, -1))
    const eye = (n, P, w, h, sol, rot) => {
      n.setAttribute('cx', f2(P[0]))
      n.setAttribute('cy', f2(P[1]))
      n.setAttribute('rx', f2(w))
      n.setAttribute('ry', f2(Math.max(0.4, h)))
      n.setAttribute('opacity', f2(sol))
      n.setAttribute('transform', `rotate(${f2(rot)} ${f2(P[0])} ${f2(P[1])})`)
    }
    eye(el.le, L, c.lw, c.lh * bk, c.lsol, c.lrot)
    eye(el.re, R, c.rw, c.rh * bk, c.rsol, c.rrot)
    el.la.setAttribute('d', arc(L, c.lw * 1.1, c.lb))
    el.la.setAttribute('opacity', f2(c.larc))
    el.ra.setAttribute('d', arc(R, c.rw * 1.1, c.rb))
    el.ra.setAttribute('opacity', f2(c.rarc))
    el.mouth.setAttribute(
      'd',
      `M${f2(x1)} ${f2(y1)}Q${f2(mx)} ${f2(my + c.mc * 2)} ${f2(x2)} ${f2(y2)}Q${f2(mx)} ${f2(my + (c.mc + c.mo) * 2)} ${f2(x1)} ${f2(y1)}Z`,
    )
    el.mouth.setAttribute('fill-opacity', f2(Math.min(1, c.mo / 2)))

    const ph = frozen ? 0 : t
    const wave = (Math.sin(ph * 4) + 1) / 2
    el.waves1.setAttribute('opacity', f2(ov.waves * wave))
    el.waves2.setAttribute('opacity', f2(ov.waves * (1.1 - wave)))
    el.spin.setAttribute('opacity', f2(ov.spin))
    el.spin.setAttribute('transform', `rotate(${f2((ph * 260) % 360)} 79 21)`)
    el.brackets.setAttribute('opacity', f2(ov.brackets))
    el.code.setAttribute('opacity', f2(ov.code))
    const typ = [0, 1, 2].map((i) => (frozen ? 1 : ((ph * 0.9 + i * 0.37) % 1)))
    el.t0.setAttribute('d', `M14 76h${f2(10 * typ[0])}`)
    el.t1.setAttribute('d', `M14 81h${f2(14 * typ[1])}`)
    el.t2.setAttribute('d', `M86 76h-${f2(12 * typ[2])}`)
    el.t3.setAttribute('d', `M86 81h-${f2(8 * typ[0])}`)
    el.tick.setAttribute('opacity', f2(ov.tick))
    el.tick.setAttribute('stroke-dashoffset', f2(1 - (frozen ? 1 : Math.min(1, since / 0.45))))
    el.bang.setAttribute('opacity', f2(ov.bang))
    el.quest.setAttribute('opacity', f2(ov.quest))
    el.quest.setAttribute('y', f2(27 + (frozen ? 0 : Math.sin(ph * 3) * 1.2)))
    el.spark.setAttribute('opacity', f2(ov.spark))
    sparks.forEach((n, i) => {
      const tw = frozen ? 1 : 0.55 + 0.45 * Math.sin(ph * 6 + i * 1.7)
      const s = SPARKS[i]
      n.setAttribute('opacity', f2(tw))
      n.setAttribute('transform', `translate(${s[0]} ${s[1]}) scale(${f2(s[2] * tw)})`)
    })
  }

  let raf = 0
  const loop = (ts) => {
    const t = ts / 1000
    const dt = Math.min(0.05, last ? t - last : 0)
    last = t
    now = t
    draw(dt, t)
    raf = requestAnimationFrame(loop)
  }
  if (reduced) draw(0, 0)
  else raf = requestAnimationFrame(loop)
  // Pause drawing while the tab is hidden.
  document.addEventListener('visibilitychange', () => {
    if (reduced) return
    cancelAnimationFrame(raf)
    last = 0
    if (!document.hidden) raf = requestAnimationFrame(loop)
  })

  return {
    get state() {
      return state
    },
    set(s) {
      if (s === state || !PRESET[s]) return
      state = s
      enteredAt = now
      svg.dataset.state = s
      if (reduced) draw(0, 0)
    },
    /** Eyes look toward (x, y) in face units, each about -1..1; null lets them wander. */
    lookAt(x, y) {
      look = x == null ? null : [Math.max(-1, Math.min(1, x)) * 3.2, Math.max(-1, Math.min(1, y)) * 2.2]
      if (reduced) draw(0, 0)
    },
  }
}
