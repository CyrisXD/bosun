import { expect, test } from '@playwright/test'
import { createHash } from 'node:crypto'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { launch, shot } from './helpers'

interface Item {
  id: string
  name: string
  health: string
  mcp: { url: string; oauth: string } | null
}

/** A stand-in for a service with an MCP server that signs in with OAuth (registration and PKCE). */
async function fakeService(): Promise<{ base: string; close: () => void }> {
  let challenge = ''
  const good = new Set<string>()
  const server = createServer((req, res) => {
    const u = new URL(req.url ?? '/', base)
    const json = (status: number, v: unknown, headers: Record<string, string> = {}): void =>
      void res.writeHead(status, { 'content-type': 'application/json', ...headers }).end(JSON.stringify(v))
    let body = ''
    req.on('data', (c) => (body += c))
    req.on('end', () => {
      if (u.pathname === '/mcp') {
        if (!good.has((req.headers.authorization ?? '').replace('Bearer ', ''))) {
          return json(401, {}, { 'www-authenticate': `Bearer resource_metadata="${base}/.well-known/oauth-protected-resource/mcp"` })
        }
        const msg = JSON.parse(body || '{}') as { id?: number; method?: string }
        const result = msg.method === 'initialize' ? { serverInfo: { name: 'tracker' }, capabilities: {} } : { tools: [{ name: 'list_issues' }, { name: 'make_issue' }] }
        return json(200, { jsonrpc: '2.0', id: msg.id ?? null, result })
      }
      if (u.pathname === '/.well-known/oauth-protected-resource/mcp') return json(200, { resource: `${base}/mcp`, authorization_servers: [base] })
      if (u.pathname === '/.well-known/oauth-authorization-server') {
        return json(200, { issuer: base, authorization_endpoint: `${base}/authorize`, token_endpoint: `${base}/token`, registration_endpoint: `${base}/register` })
      }
      if (u.pathname === '/register') return json(201, { client_id: 'bosun-client' })
      if (u.pathname === '/authorize') {
        challenge = u.searchParams.get('code_challenge') ?? ''
        const back = `${u.searchParams.get('redirect_uri')}?code=c1&state=${encodeURIComponent(u.searchParams.get('state') ?? '')}`
        return void res.writeHead(302, { location: back }).end()
      }
      if (u.pathname === '/token') {
        const q = new URLSearchParams(body)
        const made = createHash('sha256').update(q.get('code_verifier') ?? '').digest('base64url')
        if (q.get('code') !== 'c1' || made !== challenge) return json(400, { error: 'invalid_grant' })
        good.add('t1')
        return json(200, { access_token: 't1', refresh_token: 'r1', expires_in: 3600 })
      }
      json(404, {})
    })
  })
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done))
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`
  return { base, close: () => server.close() }
}

test('connectors: the catalogue, and a server that signs in in the browser and is added with its key kept in Bosun', async () => {
  test.setTimeout(60_000)
  const svc = await fakeService()
  const t = await launch()
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="mcp"]').click()
    await expect(page.locator('[data-settings-tab="mcp"]')).toHaveText('Connectors')
    await page.getByTestId('library-add').click()

    // The catalogue: one click for services that sign in, a key for the rest.
    const tile = (id: string) => page.locator(`[data-testid="connector-tile"][data-id="${id}"]`)
    await expect(tile('linear')).toContainText('Connect')
    await expect(tile('github')).toContainText('Add key')
    await shot(page, 'connectors.png')
    await tile('github').getByTestId('connector-connect').click()
    await expect(page.getByTestId('connector-help')).toContainText('personal access token')
    await expect(page.getByTestId('mcp-target')).toHaveValue('https://api.githubcopilot.com/mcp/')
    await expect(page.getByTestId('mcp-var-name')).toHaveValue('Authorization')
    await expect(page.getByTestId('mcp-var-value')).toHaveValue('Bearer ')
    await page.getByTestId('connector-back').click()

    // A server's address: Bosun signs it in through the browser.
    await page.getByTestId('connector-search').fill(`${svc.base}/mcp`)
    await expect(page.getByTestId('connector-tile')).toHaveCount(1)
    await page.getByTestId('connector-connect').click()
    await expect(page.getByTestId('connector-waiting')).toContainText('Sign in to 127.0.0.1')
    const opened = await app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])
    const authUrl = opened.at(-1)!
    expect(authUrl).toContain(`${svc.base}/authorize?`)
    expect(authUrl).toContain('code_challenge_method=S256')
    // The browser: the service sends it back to Bosun's own address.
    const back = await fetch(authUrl, { redirect: 'manual' })
    const page2 = await (await fetch(back.headers.get('location')!)).text()
    expect(page2).toContain('is connected')

    // Added and tested; its detail says it is signed in; no key anywhere the app can see.
    await expect(page.getByTestId('library-detail')).toHaveAttribute('data-name', '127-0-0-1')
    await expect(page.getByTestId('connector-signed-in')).toContainText('Signed in to 127.0.0.1')
    const item = rpc<Item[]>('library.list', { kind: 'mcp' })[0]!
    expect(item.mcp!.oauth).toMatch(/^oauth_/)
    expect(JSON.stringify(item)).not.toContain('t1')
    await expect.poll(() => rpc<Item[]>('library.list', { kind: 'mcp' })[0]!.health).toBe('ok')
    await expect(page.locator('[data-testid="library-row"][data-name="127-0-0-1"] [data-testid="health"]')).toHaveAttribute('data-health', 'ok')
    await shot(page, 'connector-signed-in.png')

    // Signing in again opens a new sign-in page.
    await page.getByTestId('connector-sign-in-again').click()
    await expect.poll(async () => (await app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])).length).toBe(opened.length + 1)
  } finally {
    svc.close()
    await t.close()
  }
})
