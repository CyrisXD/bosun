// Bosun launch page: serves the static page, takes email sign-ups into SQLite, and counts the
// installs in use (one row per install and day: a random id, the version, the OS and the chip).
// No dependencies. Every response carries strict security headers; the page loads nothing
// from other origins.
import { createServer } from 'node:http'
import { readFileSync, mkdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { DatabaseSync } from 'node:sqlite'
import { accessVerifier } from './access.mjs'
import { turnstileVerifier } from './turnstile.mjs'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), 'public')

// Only these files are ever served: no path from the request touches the filesystem.
const FILES = {
  '/': ['index.html', 'text/html; charset=utf-8'],
  '/styles.css': ['styles.css', 'text/css; charset=utf-8'],
  '/face.js': ['face.js', 'text/javascript; charset=utf-8'],
  '/app.js': ['app.js', 'text/javascript; charset=utf-8'],
  '/fonts/bricolage.woff2': ['fonts/bricolage.woff2', 'font/woff2'],
  '/favicon.svg': ['favicon.svg', 'image/svg+xml'],
  '/og.png': ['og.png', 'image/png'],
  '/apple-touch-icon.png': ['apple-touch-icon.png', 'image/png'],
  '/icon-192.png': ['icon-192.png', 'image/png'],
  '/robots.txt': ['robots.txt', 'text/plain; charset=utf-8'],
  '/sitemap.xml': ['sitemap.xml', 'application/xml; charset=utf-8'],
  '/admin.css': ['admin.css', 'text/css; charset=utf-8'],
}

const esc = (s) => String(s).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`)
// A cell starting with = + - @ would run as a formula in a spreadsheet.
const cell = (s) => `"${(/^[=+\-@\t\r]/.test(s) ? `'${s}` : s).replace(/"/g, '""')}"`

function adminPage(rows, who, used) {
  const list = rows.length
    ? rows.map((r) => `<tr><td>${esc(r.email)}</td><td><time datetime="${esc(r.created_at)}">${esc(r.created_at.replace('T', ' ').replace('Z', ' UTC'))}</time></td></tr>`).join('')
    : '<tr><td colspan="2" class="empty">No sign-ups yet.</td></tr>'
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex, nofollow"><title>Sign-ups · Bosun</title><link rel="stylesheet" href="/admin.css"></head>
<body><main><header><h1>Sign-ups <span>${rows.length}</span></h1><a class="btn" href="/admin/signups.csv" download>Download CSV</a></header>
<table><thead><tr><th>Email</th><th>Signed up</th></tr></thead><tbody>${list}</tbody></table>
<header><h1>Installs in use</h1></header>
<p class="who">Today ${used.day} · 7 days ${used.week} · 30 days ${used.month}</p>
<table><thead><tr><th>Version, system (30 days)</th><th>Installs</th></tr></thead><tbody>${
    used.kinds.length ? used.kinds.map((k) => `<tr><td>${esc(k.version)} · ${esc(k.os)} ${esc(k.arch)}</td><td>${k.n}</td></tr>`).join('') : '<tr><td colspan="2" class="empty">None counted yet.</td></tr>'
  }</tbody></table>
<p class="who">Signed in as ${esc(who)}</p></main></body></html>`
}

const HEADERS = {
  'Content-Security-Policy':
    "default-src 'none'; script-src 'self' https://challenges.cloudflare.com; frame-src https://challenges.cloudflare.com; " +
    "style-src 'self'; font-src 'self'; img-src 'self' https://cdn.sudolabs.nz; media-src https://cdn.sudolabs.nz; connect-src 'self'; " +
    "manifest-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  'X-Frame-Options': 'DENY',
  'Cross-Origin-Opener-Policy': 'same-origin',
  'Cross-Origin-Resource-Policy': 'same-origin',
  'Permissions-Policy': 'camera=(), microphone=(), geolocation=(), interest-cohort=()',
  'Strict-Transport-Security': 'max-age=31536000; includeSubDomains',
}

// Plain enough to reject junk, loose enough to accept real addresses. The local part is ASCII only
// (RFC 5322 atext), so no lookalike, zero-width or text-direction characters reach the list.
const EMAIL = /^[a-z0-9.!#$%&'*+/=?^_`{|}~-]{1,64}@(?=.{1,253}$)[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+$/i
const MAX_BODY = 4096 // a Turnstile token is up to about 2 KB

export function normaliseEmail(raw) {
  if (typeof raw !== 'string') return null
  const e = raw.trim().toLowerCase()
  if (e.length < 6 || e.length > 254 || !EMAIL.test(e)) return null
  const tld = e.slice(e.lastIndexOf('.') + 1)
  return /^[a-z]{2,}$|^xn--[a-z0-9-]+$/.test(tld) ? e : null
}

/**
 * The client a request is counted against. One IPv6 holder controls a whole /64 at least, often a
 * /56, so IPv6 is counted per /56; IPv4 per address.
 */
export function clientKey(ip) {
  const a = String(ip ?? '').trim().toLowerCase()
  const v4 = a.match(/^(?:::ffff:)?(\d{1,3}(?:\.\d{1,3}){3})$/)
  if (v4) return v4[1]
  if (!a.includes(':')) return a || '?'
  const [head, tail = ''] = a.split('::')
  const h = head ? head.split(':') : []
  const t = tail ? tail.split(':') : []
  const groups = [...h, ...Array(Math.max(0, 8 - h.length - t.length)).fill('0'), ...t].map((g) => parseInt(g || '0', 16))
  // First 56 bits: three whole groups and the high byte of the fourth.
  return `${groups.slice(0, 3).map((g) => g.toString(16)).join(':')}:${((groups[3] ?? 0) & 0xff00).toString(16)}::/56`
}

/**
 * Fixed-window counters per client and for the whole site. Only tries that are let through count
 * toward the site total, and the table of clients is capped, so a flood can neither grow memory
 * without end nor spend the site's allowance with tries that were already refused.
 */
export function limiter({ perClient = 8, global = 600, windowMs = 60 * 60 * 1000, maxClients = 20000 } = {}) {
  let start = Date.now()
  let total = 0
  const seen = new Map()
  return (ip, now = Date.now()) => {
    if (now - start > windowMs) {
      start = now
      total = 0
      seen.clear()
    }
    const key = clientKey(ip)
    const n = seen.get(key) ?? 0
    if (n === 0 && seen.size >= maxClients) return false
    if (n >= perClient || total >= global) return false
    seen.set(key, n + 1)
    total++
    return true
  }
}

/** True when Cloudflare says the visitor came over plain http. */
const plainHttp = (req) => /"scheme"\s*:\s*"http"/.test(String(req.headers['cf-visitor'] ?? ''))

export function openDb(file) {
  if (file !== ':memory:') mkdirSync(dirname(file), { recursive: true })
  const db = new DatabaseSync(file)
  db.exec(`PRAGMA journal_mode = WAL;
    CREATE TABLE IF NOT EXISTS signups (
      email TEXT PRIMARY KEY,
      created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
    ) STRICT;
    CREATE TABLE IF NOT EXISTS installs (
      day TEXT NOT NULL,
      id TEXT NOT NULL,
      version TEXT NOT NULL,
      os TEXT NOT NULL,
      arch TEXT NOT NULL,
      PRIMARY KEY (day, id)
    ) STRICT;`)
  return db
}

/**
 * What the app's daily count may carry, and nothing else: a random id, the app's version, the OS
 * and the chip. Null for anything that is not exactly that.
 */
export function cleanCount(data) {
  if (!data || typeof data !== 'object' || Array.isArray(data)) return null
  const { id, version, os, arch, ...rest } = data
  if (Object.keys(rest).length) return null
  if (typeof id !== 'string' || !/^[0-9a-f]{32}$/.test(id)) return null
  if (typeof version !== 'string' || !/^\d{1,4}\.\d{1,4}\.\d{1,4}(-[a-z0-9.]{1,20})?$/.test(version)) return null
  if (!['darwin', 'linux', 'win32'].includes(os) || !['arm64', 'x64'].includes(arch)) return null
  return { id, version, os, arch }
}

export function createApp({ db, origins = [], limit = limiter(), countLimit = limiter({ perClient: 30, global: 200000 }), access = null, human = null, launched = false, today = () => new Date().toISOString().slice(0, 10) }) {
  const count = db.prepare('INSERT OR IGNORE INTO installs (day, id, version, os, arch) VALUES (?, ?, ?, ?, ?)')
  const active = db.prepare('SELECT COUNT(DISTINCT id) AS n FROM installs WHERE day > ?')
  const byKind = db.prepare('SELECT version, os, arch, COUNT(DISTINCT id) AS n FROM installs WHERE day > ? GROUP BY version, os, arch ORDER BY n DESC, version DESC')
  const since = (days) => new Date(Date.parse(today()) - days * 86400000).toISOString().slice(0, 10)
  const installs = () => ({
    day: active.get(since(1)).n,
    week: active.get(since(7)).n,
    month: active.get(since(30)).n,
    kinds: byKind.all(since(30)),
  })
  const insert = db.prepare('INSERT OR IGNORE INTO signups (email) VALUES (?)')
  const all = db.prepare('SELECT email, created_at FROM signups ORDER BY created_at DESC, email')
  const files = Object.fromEntries(
    Object.entries(FILES).flatMap(([p, [f, type]]) => {
      try {
        let body = readFileSync(join(ROOT, f))
        // The page holds both faces: the sign-up form before the launch, the download button after.
        if (p === '/' && launched) {
          body = Buffer.from(
            body.toString('utf8').replaceAll(/ data-when="before"/g, ' data-when="before" hidden').replaceAll(/ data-when="after" hidden/g, ' data-when="after"'),
          )
        }
        return [[p, { body, type }]]
      } catch {
        return []
      }
    }),
  )

  const send = (res, status, body, type, extra = {}) => {
    res.writeHead(status, { ...HEADERS, 'Content-Type': type, ...extra })
    res.end(body)
  }
  const json = (res, status, obj) => send(res, status, JSON.stringify(obj), 'application/json', { 'Cache-Control': 'no-store' })

  return (req, res) => {
    const url = new URL(req.url ?? '/', 'http://x')
    const path = url.pathname

    // Visitors on plain http go to https before anything is typed; nothing is accepted over http.
    if (origins.length && plainHttp(req)) {
      if (req.method === 'GET' || req.method === 'HEAD')
        return send(res, 301, '', 'text/plain', { Location: `${origins[0]}${path}${url.search}`, 'Cache-Control': 'no-store' })
      return json(res, 403, { error: 'Use https.' })
    }

    if (path === '/healthz') return send(res, 200, 'ok', 'text/plain')

    if (path === '/admin' || path === '/admin/' || path === '/admin/signups.csv') {
      const private_ = { 'Cache-Control': 'no-store', 'X-Robots-Tag': 'noindex, nofollow' }
      if (!access) return send(res, 404, 'Not found', 'text/plain', private_)
      if (req.method !== 'GET') return send(res, 405, 'Method not allowed', 'text/plain', private_)
      access(req.headers['cf-access-jwt-assertion']).then((who) => {
        if (!who) return send(res, 403, 'Sign in through Cloudflare Access.', 'text/plain', private_)
        const rows = all.all()
        if (path.endsWith('.csv')) {
          const csv = ['email,signed_up', ...rows.map((r) => `${cell(r.email)},${cell(r.created_at)}`)].join('\r\n') + '\r\n'
          const day = new Date().toISOString().slice(0, 10)
          return send(res, 200, csv, 'text/csv; charset=utf-8', { ...private_, 'Content-Disposition': `attachment; filename="bosun-signups-${day}.csv"` })
        }
        send(res, 200, adminPage(rows, who, installs()), 'text/html; charset=utf-8', private_)
      })
      return
    }

    // The app's daily count. No address is stored, only used to turn a flood away.
    if (path === '/api/count') {
      if (req.method !== 'POST') return json(res, 405, { error: 'Use POST.' })
      if (String(req.headers['content-type'] ?? '').split(';')[0].trim() !== 'application/json') return json(res, 415, { error: 'Send JSON.' })
      if (!countLimit(String(req.headers['cf-connecting-ip'] ?? req.socket.remoteAddress ?? '?'))) return json(res, 429, { error: 'Too many.' })
      let size = 0
      const chunks = []
      req.on('data', (c) => {
        size += c.length
        if (size > 512) {
          json(res, 413, { error: 'Too large.' })
          req.destroy()
        } else chunks.push(c)
      })
      req.on('end', () => {
        if (res.headersSent) return
        let seen = null
        try {
          seen = cleanCount(JSON.parse(Buffer.concat(chunks).toString('utf8')))
        } catch {
          // Not JSON: refused below.
        }
        if (!seen) return json(res, 422, { error: 'Not a count.' })
        try {
          count.run(today(), seen.id, seen.version, seen.os, seen.arch)
        } catch (err) {
          console.error('count store failed', err.code ?? 'error')
          return json(res, 500, { error: 'Try again later.' })
        }
        send(res, 204, '', 'text/plain', { 'Cache-Control': 'no-store' })
      })
      return
    }

    if (path === '/api/notify') {
      if (req.method !== 'POST') return json(res, 405, { error: 'Use POST.' })
      // Browsers always send Origin on a POST. One from another site is refused.
      const origin = req.headers.origin
      if (origins.length && origin && !origins.includes(origin)) return json(res, 403, { error: 'Not allowed.' })
      const type = String(req.headers['content-type'] ?? '').split(';')[0].trim()
      const form = type === 'application/x-www-form-urlencoded'
      if (type !== 'application/json' && !form) return json(res, 415, { error: 'Send JSON.' })
      const ip = String(req.headers['cf-connecting-ip'] ?? req.socket.remoteAddress ?? '?')
      if (!limit(ip)) return json(res, 429, { error: 'Too many tries. Wait a while and try again.' })

      let size = 0
      const chunks = []
      req.on('data', (c) => {
        size += c.length
        if (size > MAX_BODY) {
          json(res, 413, { error: 'Too large.' })
          req.destroy()
        } else chunks.push(c)
      })
      req.on('end', async () => {
        if (res.headersSent) return
        let data
        try {
          const raw = Buffer.concat(chunks).toString('utf8')
          data = form ? Object.fromEntries(new URLSearchParams(raw)) : JSON.parse(raw)
        } catch {
          return json(res, 400, { error: 'That did not come through. Try again.' })
        }
        const done = () =>
          form ? send(res, 303, '', 'text/plain', { Location: '/?joined=1' }) : json(res, 200, { ok: true })
        // A filled hidden field means a bot: say yes, keep nothing.
        if (data && typeof data.website === 'string' && data.website !== '') return done()
        const email = normaliseEmail(data?.email)
        if (!email) {
          return form
            ? send(res, 303, '', 'text/plain', { Location: '/?invalid=1' })
            : json(res, 422, { error: 'That doesn’t look like an email address.' })
        }
        // Cloudflare Turnstile: the browser proves it is not a script before anything is stored.
        if (human) {
          const verdict = await human(data['cf-turnstile-response'], ip)
          if (verdict !== 'ok') {
            if (form) return send(res, 303, '', 'text/plain', { Location: '/?check=1' })
            return verdict === 'unavailable'
              ? json(res, 503, { error: 'Couldn’t check the sign-up just now. Try again in a minute.' })
              : json(res, 403, { error: 'The quick check didn’t pass. Try again.', check: true })
          }
        }
        try {
          insert.run(email) // An address already on the list gets the same answer: nothing to learn here.
        } catch (err) {
          console.error('signup store failed', err.code ?? 'error')
          return json(res, 500, { error: 'Something broke on our side. Try again in a minute.' })
        }
        done()
      })
      return
    }

    if (req.method !== 'GET' && req.method !== 'HEAD') return send(res, 405, 'Method not allowed', 'text/plain')
    const f = files[path]
    if (!f) return send(res, 404, 'Not found', 'text/plain')
    const cache = path === '/' ? 'no-cache' : path.startsWith('/fonts/') ? 'public, max-age=31536000, immutable' : 'no-cache'
    send(res, 200, req.method === 'HEAD' ? '' : f.body, f.type, { 'Cache-Control': cache })
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const port = Number(process.env.PORT ?? 8080)
  const db = openDb(process.env.DB_PATH ?? '/data/signups.db')
  const origins = (process.env.ALLOWED_ORIGINS ?? '').split(',').map((s) => s.trim()).filter(Boolean)
  const team = process.env.ACCESS_TEAM_DOMAIN
  const aud = process.env.ACCESS_AUD
  const access = team && aud ? accessVerifier({ team, aud }) : null
  const secret = process.env.TURNSTILE_SECRET
  const human = secret ? turnstileVerifier({ secret, hostname: new URL(origins[0] ?? 'https://localhost').hostname }) : null
  if (!human) console.warn('TURNSTILE_SECRET not set: sign-ups are not checked by Turnstile')
  // LAUNCHED=1 once the first release is out: the page offers the download instead of the sign-up.
  const server = createServer(createApp({ db, origins, access, human, launched: process.env.LAUNCHED === '1' }))
  server.headersTimeout = 10_000
  server.requestTimeout = 15_000
  server.listen(port, () => console.log(`bosun landing on :${port}`))
  const stop = () => server.close(() => (db.close(), process.exit(0)))
  process.on('SIGTERM', stop)
  process.on('SIGINT', stop)
}
