import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { createApp, limiter, normaliseEmail, openDb } from './server.mjs'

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
  assert.equal((await post(s.base, { email: 'a@x.com', pad: 'x'.repeat(2000) })).status, 413)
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
