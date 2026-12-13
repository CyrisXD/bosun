import { expect, test } from '@playwright/test'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { launch, shot } from './helpers'

interface Account {
  id: string
  name: string
  harness: string
  provider: string
  model: string
}

test('signing in with OpenRouter adds an account without copying a key', async () => {
  // A stand-in OpenRouter that swaps any code for a key.
  const router = createServer((req, res) => {
    let body = ''
    req.on('data', (c) => (body += c))
    req.on('end', () => {
      if (req.url === '/api/v1/auth/keys' && req.method === 'POST') {
        const sent = JSON.parse(body) as { code: string; code_verifier: string }
        if (sent.code && sent.code_verifier) return void res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ key: 'sk-or-v1-e2e' }))
      }
      res.writeHead(404).end()
    })
  })
  await new Promise<void>((done) => router.listen(0, '127.0.0.1', done))
  const base = `http://127.0.0.1:${(router.address() as AddressInfo).port}`
  const t = await launch({ BOSUN_OPENROUTER_URL: base })
  const { page, rpc, app } = t
  try {
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="accounts"]').click()

    // Pick the agent; the model can stay its default.
    await page.getByTestId('account-signin-openrouter').click()
    const form = page.getByTestId('account-openrouter-form')
    await expect(form).toBeVisible()
    await page.getByTestId('account-openrouter-harness').selectOption('fake')
    await shot(page, 'openrouter-signin.png')
    await page.getByTestId('account-openrouter-start').click()

    // The browser opens OpenRouter's page; the card waits for it.
    const card = page.getByTestId('account-signin')
    await expect(card).toHaveAttribute('data-state', 'waiting')
    await expect(card).toContainText('Finish signing in to OpenRouter')
    const opened = await app.evaluate(() => (globalThis as { bosunOpened?: string[] }).bosunOpened ?? [])
    const url = new URL(opened.at(-1)!)
    expect(url.origin + url.pathname).toBe(`${base}/auth`)
    await shot(page, 'openrouter-waiting.png')

    // OpenRouter sends the browser back to Bosun with a code.
    const back = new URL(url.searchParams.get('callback_url')!)
    back.hostname = '127.0.0.1'
    back.searchParams.set('code', 'any-code')
    back.searchParams.set('state', url.searchParams.get('state')!)
    const page2 = await (await fetch(back)).text()
    expect(page2).toContain('Signed in to OpenRouter')

    await expect(card).toHaveAttribute('data-state', 'done')
    await expect(page.getByTestId('account-signin-result')).toContainText('Added OpenRouter')
    const added = rpc<Account[]>('account.list').find((a) => a.provider === 'openrouter')!
    expect(added).toMatchObject({ name: 'OpenRouter', harness: 'fake', model: '~anthropic/claude-sonnet-latest' })
    await shot(page, 'openrouter-added.png')
  } finally {
    await t.close()
    router.close()
  }
})
