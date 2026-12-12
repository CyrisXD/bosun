// Bosun launch page: serves the static page and takes email sign-ups into SQLite.
// No dependencies. Every response carries strict security headers; the page loads nothing
// from other origins.
import { createServer } from 'node:http'
import { readFileSync, mkdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { DatabaseSync } from 'node:sqlite'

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
}

const HEADERS = {
  'Content-Security-Policy':
    "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self'; connect-src 'self'; " +
    "manifest-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  'X-Frame-Options': 'DENY',
  'Cross-Origin-Opener-Policy': 'same-origin',
  'Cross-Origin-Resource-Policy': 'same-origin',
  'Permissions-Policy': 'camera=(), microphone=(), geolocation=(), interest-cohort=()',
  'Strict-Transport-Security': 'max-age=31536000; includeSubDomains',
}

// Plain enough to reject junk, loose enough to accept real addresses.
const EMAIL = /^[^\s@<>()[\]\\,;:"]{1,64}@(?=.{1,253}$)[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+$/i
const MAX_BODY = 1024

export function normaliseEmail(raw) {
  if (typeof raw !== 'string') return null
  const e = raw.trim().toLowerCase()
  if (e.length < 6 || e.length > 254 || !EMAIL.test(e)) return null
  const tld = e.slice(e.lastIndexOf('.') + 1)
  return /^[a-z]{2,}$|^xn--[a-z0-9-]+$/.test(tld) ? e : null
}

/** Fixed-window counters: per client and for the whole site, so a flood is bounded either way. */
export function limiter({ perClient = 8, global = 600, windowMs = 60 * 60 * 1000 } = {}) {
  let start = Date.now()
  let total = 0
  const seen = new Map()
  return (key, now = Date.now()) => {
    if (now - start > windowMs) {
      start = now
      total = 0
      seen.clear()
    }
    const n = (seen.get(key) ?? 0) + 1
    seen.set(key, n)
    total++
    return n <= perClient && total <= global
  }
}

export function openDb(file) {
  if (file !== ':memory:') mkdirSync(dirname(file), { recursive: true })
  const db = new DatabaseSync(file)
  db.exec(`PRAGMA journal_mode = WAL;
    CREATE TABLE IF NOT EXISTS signups (
      email TEXT PRIMARY KEY,
      created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
    ) STRICT;`)
  return db
}

export function createApp({ db, origins = [], limit = limiter() }) {
  const insert = db.prepare('INSERT OR IGNORE INTO signups (email) VALUES (?)')
  const files = Object.fromEntries(
    Object.entries(FILES).flatMap(([p, [f, type]]) => {
      try {
        return [[p, { body: readFileSync(join(ROOT, f)), type }]]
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

    if (path === '/healthz') return send(res, 200, 'ok', 'text/plain')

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
      req.on('end', () => {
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
  const server = createServer(createApp({ db, origins }))
  server.headersTimeout = 10_000
  server.requestTimeout = 15_000
  server.listen(port, () => console.log(`bosun landing on :${port}`))
  const stop = () => server.close(() => (db.close(), process.exit(0)))
  process.on('SIGTERM', stop)
  process.on('SIGINT', stop)
}
