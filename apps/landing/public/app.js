import { createFace } from './face.js'

const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches
const face = createFace(document.getElementById('face'), { reduced })
const box = document.querySelector('.face')
const form = document.getElementById('notify')
const input = document.getElementById('email')
const button = form.querySelector('button')
const note = document.getElementById('note')
const done = document.getElementById('done')
const NOTE = note.textContent
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/

let busy = false
let joined = false
let lastInput = performance.now()

// The eyes follow the pointer around the page.
addEventListener('pointermove', (e) => {
  lastInput = performance.now()
  if (document.activeElement === input) return
  const r = box.getBoundingClientRect()
  const cx = r.left + r.width / 2
  const cy = r.top + r.height / 2
  face.lookAt((e.clientX - cx) / (innerWidth / 2), (e.clientY - cy) / (innerHeight / 2))
})
document.addEventListener('pointerleave', () => document.activeElement !== input && face.lookAt(null))

// While typing, the bot listens and reads along the address.
const measure = document.createElement('canvas').getContext('2d')
function readAlong() {
  const r = box.getBoundingClientRect()
  const ir = input.getBoundingClientRect()
  measure.font = getComputedStyle(input).font
  const caret = ir.left + parseFloat(getComputedStyle(input).paddingLeft) + Math.min(measure.measureText(input.value).width, ir.width)
  face.lookAt((caret - (r.left + r.width / 2)) / (r.width * 0.9), 1)
}
input.addEventListener('focus', () => {
  if (busy || joined) return
  face.set('listening')
  readAlong()
})
input.addEventListener('input', () => {
  lastInput = performance.now()
  if (form.dataset.state === 'invalid' || form.dataset.state === 'error') setNote('')
  if (!busy) face.set('listening')
  readAlong()
})
input.addEventListener('blur', () => {
  if (busy || joined) return
  face.lookAt(null)
  if (face.state === 'listening' || face.state === 'confused') face.set('idle')
})

function setNote(state, text = NOTE) {
  if (state) form.dataset.state = state
  else delete form.dataset.state
  note.textContent = text
}

// Cloudflare Turnstile proves the visitor is a browser, not a script. It runs quietly and shows a
// checkbox only when Cloudflare is unsure. Each token is good for one sign-up.
let widget = null
let token = ''
let waiting = []
const settle = (t) => {
  token = t
  waiting.forEach((w) => w(t))
  waiting = []
}
function renderCheck() {
  if (widget !== null || !window.turnstile) return
  widget = window.turnstile.render('#check', {
    sitekey: form.dataset.sitekey,
    action: 'signup',
    theme: 'dark',
    appearance: 'interaction-only',
    callback: (t) => settle(t),
    'expired-callback': () => (token = ''),
    'error-callback': () => settle(''),
  })
}
const ready = setInterval(() => {
  if (window.turnstile) {
    clearInterval(ready)
    renderCheck()
  }
}, 100)
function getToken() {
  if (token) return Promise.resolve(token)
  renderCheck()
  return new Promise((resolve) => {
    waiting.push(resolve)
    setTimeout(() => resolve(''), 20000)
  })
}
function resetCheck() {
  token = ''
  if (widget !== null) window.turnstile.reset(widget)
}

function finish(email) {
  joined = true
  face.lookAt(null)
  face.set('celebrating')
  setTimeout(() => face.set('success'), 2400)
  document.getElementById('done-email').textContent = email || 'you'
  form.hidden = true
  done.hidden = false
  done.focus()
}

form.addEventListener('submit', async (e) => {
  e.preventDefault()
  if (busy) return
  const email = input.value.trim()
  if (!EMAIL.test(email)) {
    face.set('confused')
    setNote('invalid', email ? 'That doesn’t look like an email address.' : 'Type your email address first.')
    input.focus()
    return
  }
  busy = true
  button.disabled = true
  button.firstElementChild.textContent = 'Sending…'
  face.lookAt(null)
  face.set('thinking')
  setNote('')
  const started = performance.now()
  try {
    const check = await getToken()
    if (!check) {
      face.set('confused')
      setNote('error', 'Cloudflare’s quick check didn’t finish. Tick the box if one shows, or reload and try again.')
      return
    }
    const res = await fetch('/api/notify', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ email, website: form.elements.website.value, 'cf-turnstile-response': check }),
    })
    resetCheck()
    const body = await res.json().catch(() => ({}))
    // Let the bot think for a beat, so the answer doesn't snap in.
    await new Promise((r) => setTimeout(r, Math.max(0, 700 - (performance.now() - started))))
    if (res.ok) return finish(email)
    face.set(res.status === 422 ? 'confused' : 'error')
    setNote(res.status === 422 ? 'invalid' : 'error', body.error || 'Something went wrong. Try again.')
  } catch {
    resetCheck()
    face.set('error')
    setNote('error', 'Couldn’t reach the server. Check your connection and try again.')
  } finally {
    busy = false
    button.disabled = false
    button.firstElementChild.textContent = 'Notify me'
  }
})

// Fallback without JavaScript lands back here with the result in the address.
const q = new URLSearchParams(location.search)
if (q.has('joined')) finish('')
else if (q.has('invalid')) setNote('invalid', 'That doesn’t look like an email address.')
else if (q.has('check')) setNote('error', 'Signing up needs JavaScript on, for Cloudflare’s quick check.')
if (q.size) history.replaceState(null, '', '/')

// Left alone, the bot shows what it does: thinks, works, gets it done.
if (!reduced) {
  const SHOW = [['thinking', 2200], ['coding', 2600], ['success', 1800]]
  let i = -1
  const step = () => {
    const quiet = performance.now() - lastInput > 5000
    const free = !busy && !joined && document.activeElement !== input && !document.hidden
    if (i >= 0 && (!free || !quiet)) i = -1
    if (free && (quiet || i >= 0)) {
      i++
      if (i < SHOW.length) {
        face.lookAt(null)
        face.set(SHOW[i][0])
        return setTimeout(step, SHOW[i][1])
      }
      face.set('idle')
      i = -1
      return setTimeout(step, 9000)
    }
    if (free && face.state !== 'idle' && face.state !== 'confused' && face.state !== 'error') face.set('idle')
    setTimeout(step, 1500)
  }
  setTimeout(step, 4500)
}

// The teaser plays in a dialog; the file only loads once someone asks for it.
const player = document.getElementById('player')
const video = document.getElementById('video')
const SRC = 'https://cdn.sudolabs.nz/bosun/bosun-teaser.mp4'
document.getElementById('watch').addEventListener('click', () => {
  if (!video.src) video.src = SRC
  player.showModal()
  video.play().catch(() => {})
})
document.getElementById('close').addEventListener('click', () => player.close())
player.addEventListener('click', (e) => e.target === player && player.close())
player.addEventListener('close', () => video.pause())
