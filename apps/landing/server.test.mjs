import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { cleanCount, createApp, limiter, normaliseEmail, openDb } from './server.mjs'

async function start(opts = {}) {
  const db = openDb(':memory:')
  const server = createServer(createApp({ db, origins: ['https://bosun.sudolabs.nz'], ...opts }))
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  const base = `http://127.0.0.1:${server.address().port}`
  const rows = () => db.prepare('SELECT email FROM signups ORDER BY email').all().map((r) => r.email)
  return { base, rows, close: () => new Promise((r) => server.close(r)) }
}
const post = (base, body, headers = {}) =>
  fetch(`${base}/api/notify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Origin: 'https://bosun.sudolabs.nz', ...headers },
    body: typeof body === 'string' ? body : JSON.stringify(body),
    redirect: 'manual',
  })

test('email rules', () => {
  assert.equal(normaliseEmail('  Ann@Example.COM '), 'ann@example.com')
  for (const bad of ['', 'a@b', 'no-at.example.com', 'a@b.c', 'a b@x.com', '<x>@x.com', 'a@-x.com', 'x'.repeat(65) + '@x.com', 1, null])
    assert.equal(normaliseEmail(bad), null, String(bad))
})

test('signs up once, same answer the second time', async () => {
  const s = await start()
  assert.equal((await post(s.base, { email: 'Ann@Example.com' })).status, 200)
  const again = await post(s.base, { email: 'ann@example.com' })
  assert.equal(again.status, 200)
  assert.deepEqual(await again.json(), { ok: true })
  assert.deepEqual(s.rows(), ['ann@example.com'])
  await s.close()
})

test('refuses bad input, other sites, wrong types, big bodies', async () => {
  const s = await start()
  assert.equal((await post(s.base, { email: 'nope' })).status, 422)
  assert.equal((await post(s.base, '{bad json')).status, 400)
  assert.equal((await post(s.base, { email: 'a@x.com' }, { Origin: 'https://evil.example' })).status, 403)
  assert.equal((await post(s.base, { email: 'a@x.com' }, { 'Content-Type': 'text/plain' })).status, 415)
  assert.equal((await post(s.base, { email: 'a@x.com', pad: 'x'.repeat(5000) })).status, 413)
  assert.equal((await fetch(`${s.base}/api/notify`)).status, 405)
  assert.deepEqual(s.rows(), [])
  await s.close()
})

test('honeypot is accepted and dropped', async () => {
  const s = await start()
  assert.equal((await post(s.base, { email: 'bot@x.com', website: 'spam.biz' })).status, 200)
  assert.deepEqual(s.rows(), [])
  await s.close()
})

test('form post without JavaScript redirects back', async () => {
  const s = await start()
  const res = await post(s.base, 'email=form%40x.com&website=', { 'Content-Type': 'application/x-www-form-urlencoded' })
  assert.equal(res.status, 303)
  assert.equal(res.headers.get('location'), '/?joined=1')
  assert.deepEqual(s.rows(), ['form@x.com'])
  await s.close()
})

test('rate limit per client', async () => {
  const s = await start({ limit: limiter({ perClient: 2 }) })
  const h = { 'CF-Connecting-IP': '1.2.3.4' }
  assert.equal((await post(s.base, { email: 'a@x.com' }, h)).status, 200)
  assert.equal((await post(s.base, { email: 'b@x.com' }, h)).status, 200)
  assert.equal((await post(s.base, { email: 'c@x.com' }, h)).status, 429)
  assert.equal((await post(s.base, { email: 'c@x.com' }, { 'CF-Connecting-IP': '5.6.7.8' })).status, 200)
  await s.close()
})

test('serves only known files, with strict headers', async () => {
  const s = await start()
  const home = await fetch(`${s.base}/`)
  assert.equal(home.status, 200)
  assert.match(home.headers.get('content-security-policy'), /default-src 'none'/)
  assert.equal(home.headers.get('x-frame-options'), 'DENY')
  assert.match(await home.text(), /Notify me/)
  for (const p of ['/../server.mjs', '/%2e%2e/server.mjs', '/server.mjs', '/public/index.html'])
    assert.equal((await fetch(`${s.base}${p}`)).status, 404, p)
  await s.close()
})

test('admin: off without Access config, needs a valid Access token, exports safe CSV', async () => {
  const { generateKeyPairSync, sign } = await import('node:crypto')
  const { accessVerifier } = await import('./access.mjs')
  const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 })
  const jwk = { ...publicKey.export({ format: 'jwk' }), kid: 'k1', alg: 'RS256' }
  const team = 'team.cloudflareaccess.com'
  const aud = 'aud-1'
  const token = (claims, kid = 'k1', key = privateKey) => {
    const enc = (o) => Buffer.from(JSON.stringify(o)).toString('base64url')
    const body = `${enc({ alg: 'RS256', kid })}.${enc(claims)}`
    return `${body}.${sign('RSA-SHA256', Buffer.from(body), key).toString('base64url')}`
  }
  const exp = Math.floor(Date.now() / 1000) + 600
  const good = token({ aud: [aud], iss: `https://${team}`, exp, email: 'owner@x.com' })

  const off = await start()
  assert.equal((await fetch(`${off.base}/admin`)).status, 404)
  await off.close()

  const s = await start({ access: accessVerifier({ team, aud, keys: async () => ({ keys: [jwk] }) }) })
  await post(s.base, { email: 'ann@x.com' })
  await post(s.base, { email: '=cmd@x.com' })
  const get = (p, t) => fetch(`${s.base}${p}`, { headers: t ? { 'Cf-Access-Jwt-Assertion': t } : {} })
  assert.equal((await get('/admin')).status, 403)
  const other = generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey
  for (const bad of [
    'x.y.z',
    token({ aud: ['other'], iss: `https://${team}`, exp, email: 'a@x.com' }),
    token({ aud: [aud], iss: 'https://evil', exp, email: 'a@x.com' }),
    token({ aud: [aud], iss: `https://${team}`, exp: 1, email: 'a@x.com' }),
    token({ aud: [aud], iss: `https://${team}`, exp, email: 'a@x.com' }, 'k1', other),
    token({ aud: [aud], iss: `https://${team}`, exp, email: 'a@x.com' }, 'nope'),
  ])
    assert.equal((await get('/admin', bad)).status, 403)

  const page = await get('/admin', good)
  assert.equal(page.status, 200)
  assert.equal(page.headers.get('cache-control'), 'no-store')
  const html = await page.text()
  assert.match(html, /ann@x\.com/)
  assert.match(html, /owner@x\.com/)
  const csv = await get('/admin/signups.csv', good)
  assert.equal(csv.status, 200)
  assert.match(csv.headers.get('content-disposition'), /attachment; filename="bosun-signups-/)
  const text = await csv.text()
  assert.match(text, /^email,signed_up\r\n/)
  assert.match(text, /"'=cmd@x\.com"/)
  assert.equal((await fetch(`${s.base}/admin`, { method: 'POST', headers: { 'Cf-Access-Jwt-Assertion': good } })).status, 405)
  await s.close()
})

test('rate limit: IPv6 counted per /56, refused tries spend nothing, client table is capped', async () => {
  const { clientKey } = await import('./server.mjs')
  assert.equal(clientKey('2001:db8:1:2a00::1'), clientKey('2001:db8:1:2aff:ffff::9'))
  assert.notEqual(clientKey('2001:db8:1:2a00::1'), clientKey('2001:db8:1:2b00::1'))
  assert.equal(clientKey('::ffff:1.2.3.4'), '1.2.3.4')

  // One holder rotating addresses inside its block gets one allowance, not one per address.
  const lim = limiter({ perClient: 3, global: 100 })
  let ok = 0
  for (let i = 0; i < 500; i++) if (lim(`2001:db8:1:2a00::${i.toString(16)}`)) ok++
  assert.equal(ok, 3)
  // Its refused tries did not use up the site's allowance: other visitors still get in.
  assert.equal(lim('203.0.113.7'), true)

  const capped = limiter({ perClient: 1, global: 1e9, maxClients: 10 })
  for (let i = 0; i < 10; i++) assert.equal(capped(`198.51.100.${i}`), true)
  assert.equal(capped('198.51.100.200'), false)
})

test('plain http: GET moves to https, POST is refused', async () => {
  const s = await start()
  const h = { 'CF-Visitor': '{"scheme":"http"}' }
  const get = await fetch(`${s.base}/?a=1`, { headers: h, redirect: 'manual' })
  assert.equal(get.status, 301)
  assert.equal(get.headers.get('location'), 'https://bosun.sudolabs.nz/?a=1')
  assert.equal((await post(s.base, { email: 'a@x.com' }, h)).status, 403)
  assert.deepEqual(s.rows(), [])
  assert.equal((await fetch(`${s.base}/`, { headers: { 'CF-Visitor': '{"scheme":"https"}' } })).status, 200)
  await s.close()
})

test('email: non-ASCII local parts are refused', () => {
  for (const bad of ['ann‮@x.com', 'a​nn@x.com', 'аnn@x.com']) assert.equal(normaliseEmail(bad), null)
  assert.equal(normaliseEmail("o'brien+bosun@x.co.nz"), "o'brien+bosun@x.co.nz")
})

test('access: made-up key ids refetch the certs at most once a minute', async () => {
  const { accessVerifier } = await import('./access.mjs')
  let fetches = 0
  let t = 1_000_000
  const v = accessVerifier({ team: 't', aud: 'a', now: () => t, keys: async () => (fetches++, { keys: [] }) })
  const tok = (kid) => `${Buffer.from(JSON.stringify({ alg: 'RS256', kid })).toString('base64url')}.e30.c2ln`
  for (let i = 0; i < 50; i++) assert.equal(await v(tok(`k${i}`)), null)
  assert.equal(fetches, 1)
  t += 61_000
  await v(tok('again'))
  assert.equal(fetches, 2)
})

test('turnstile: sign-ups need a passing check; failures store nothing', async () => {
  const { turnstileVerifier } = await import('./turnstile.mjs')
  const answers = { good: { success: true, hostname: 'bosun.sudolabs.nz' }, other: { success: true, hostname: 'evil.example' }, bad: { success: false } }
  let sent
  const human = turnstileVerifier({
    secret: 's',
    hostname: 'bosun.sudolabs.nz',
    fetchImpl: async (_u, init) => {
      sent = init.body
      const r = sent.get('response')
      if (r === 'down-down-down') throw new Error('net')
      return new Response(JSON.stringify(answers[r.split('-')[0]] ?? { success: false }))
    },
  })
  const s = await start({ human })
  assert.equal((await post(s.base, { email: 'a@x.com' })).status, 403)
  assert.equal((await post(s.base, { email: 'a@x.com', 'cf-turnstile-response': 'bad-token-1' })).status, 403)
  assert.equal((await post(s.base, { email: 'a@x.com', 'cf-turnstile-response': 'other-token-1' })).status, 403)
  assert.equal((await post(s.base, { email: 'a@x.com', 'cf-turnstile-response': 'down-down-down' })).status, 503)
  assert.deepEqual(s.rows(), [])
  const ok = await post(s.base, { email: 'a@x.com', 'cf-turnstile-response': 'good-token-1' }, { 'CF-Connecting-IP': '203.0.113.9' })
  assert.equal(ok.status, 200)
  assert.equal(sent.get('remoteip'), '203.0.113.9')
  assert.equal(sent.get('secret'), 's')
  assert.deepEqual(s.rows(), ['a@x.com'])
  const form = await post(s.base, 'email=b%40x.com', { 'Content-Type': 'application/x-www-form-urlencoded' })
  assert.equal(form.headers.get('location'), '/?check=1')
  await s.close()
})

test('count: one row per install and day, exactly four fields, nothing else kept', async () => {
  const db = openDb(':memory:')
  let day = '2027-01-05'
  const server = createServer(createApp({ db, origins: ['https://bosun.sudolabs.nz'], today: () => day }))
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  const base = `http://127.0.0.1:${server.address().port}`
  const count = (body, headers = {}) =>
    fetch(`${base}/api/count`, { method: 'POST', headers: { 'Content-Type': 'application/json', ...headers }, body: typeof body === 'string' ? body : JSON.stringify(body) })
  const a = { id: 'a'.repeat(32), version: '0.1.0-beta.1', os: 'darwin', arch: 'arm64' }
  const b = { id: 'b'.repeat(32), version: '0.1.0', os: 'linux', arch: 'x64' }
  assert.equal((await count(a)).status, 204)
  assert.equal((await count(a)).status, 204)
  assert.equal((await count(b)).status, 204)
  day = '2027-01-06'
  assert.equal((await count(a)).status, 204)
  assert.deepEqual(
    db.prepare('SELECT * FROM installs ORDER BY day, id').all().map((r) => ({ ...r })),
    [{ day: '2027-01-05', ...a }, { day: '2027-01-05', ...b }, { day: '2027-01-06', ...a }],
  )
  // Anything more, less or other than the four fields is refused.
  for (const bad of [{ ...a, email: 'x@y.nz' }, { ...a, id: 'short' }, { ...a, id: 'A'.repeat(32) }, { ...a, version: '<b>' }, { ...a, os: 'beos' }, { ...a, arch: 'mips' }, { id: a.id }, [a], 'null', 'not json'])
    assert.equal((await count(bad)).status, 422, JSON.stringify(bad))
  assert.equal(cleanCount({ ...a, extra: 1 }), null)
  assert.equal((await count('x'.repeat(600))).status, 413)
  assert.equal((await fetch(`${base}/api/count`)).status, 405)
  assert.equal((await count(JSON.stringify(a), { 'Content-Type': 'text/plain' })).status, 415)
  assert.equal(db.prepare('SELECT COUNT(*) AS n FROM installs').get().n, 3)
  await new Promise((r) => server.close(r))
})

test('count: a flood from one client is turned away', async () => {
  const db = openDb(':memory:')
  const server = createServer(createApp({ db, countLimit: limiter({ perClient: 2 }) }))
  await new Promise((r) => server.listen(0, '127.0.0.1', r))
  const base = `http://127.0.0.1:${server.address().port}`
  const send = (n) => fetch(`${base}/api/count`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id: String(n).repeat(32), version: '1.0.0', os: 'linux', arch: 'arm64' }) })
  assert.deepEqual([(await send(1)).status, (await send(2)).status, (await send(3)).status], [204, 204, 429])
  await new Promise((r) => server.close(r))
})

test('the page offers the sign-up before the launch and the download after', async () => {
  const before = await start()
  const a = await (await fetch(`${before.base}/`)).text()
  assert.match(a, /<form id="notify" data-when="before" /)
  assert.match(a, /<div class="get" data-when="after" hidden>/)
  await before.close()
  const after = await start({ launched: true })
  const b = await (await fetch(`${after.base}/`)).text()
  assert.match(b, /<form id="notify" data-when="before" hidden /)
  assert.match(b, /<div class="get" data-when="after">\s*<a class="button" href="https:\/\/github\.com\/CyrisXD\/bosun\/releases">/)
  assert.doesNotMatch(b, /data-when="after" hidden/)
  await after.close()
})
