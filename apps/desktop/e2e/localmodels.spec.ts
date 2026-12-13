import { expect, test } from '@playwright/test'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { launch, say, shot } from './helpers'

interface Row {
  id: string
  name: string
  chat_id: string
  provider?: string
  model?: string
}

test('a model served on this Mac becomes an account in one click and costs nothing', async () => {
  // A stand-in Ollama: one model with its context, and the Messages API.
  const ollama = createServer((req, res) => {
    let body = ''
    req.on('data', (c) => (body += c))
    req.on('end', () => {
      const json = (v: unknown): void => void res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(v))
      if (req.url === '/v1/models') return json({ object: 'list', data: [{ id: 'qwen3-coder:30b', context_length: 65536 }, { id: 'gpt-oss:20b' }] })
      if (req.url === '/v1/messages') {
        const msg = JSON.parse(body) as { model: string }
        return json({ id: 'msg_1', type: 'message', role: 'assistant', model: msg.model, content: [{ type: 'text', text: 'local pong' }], usage: { input_tokens: 30, output_tokens: 2 } })
      }
      res.writeHead(404).end()
    })
  })
  await new Promise<void>((done) => ollama.listen(0, '127.0.0.1', done))
  const base = `http://127.0.0.1:${(ollama.address() as AddressInfo).port}`
  const t = await launch({ BOSUN_LOCAL_MODELS: `ollama=${base},splash=http://127.0.0.1:9` })
  const { page, rpc } = t
  try {
    const bot = rpc<Row>('bot.create', { name: 'Local', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="accounts"]').click()
    const local = page.getByTestId('local-models')
    const ollamaRow = local.locator('[data-testid="local-server"][data-kind="ollama"]')
    await expect(ollamaRow.getByTestId('local-server-status')).toHaveText('Running · 2 models')
    await expect(ollamaRow.getByTestId('local-model')).toContainText('qwen3-coder:30b · 64k context')
    // Splash is there but not answering: it can be started (never from a test, which says so).
    const splashRow = local.locator('[data-testid="local-server"][data-kind="splash"]')
    await expect(splashRow.getByTestId('local-server-status')).toHaveText('Installed, not running')
    await expect(splashRow.getByTestId('local-server-start')).toBeVisible()
    await shot(page, 'local-models.png')

    // The test's agent stands in for Claude Code.
    await ollamaRow.getByTestId('local-agent').selectOption('fake')
    await ollamaRow.getByTestId('local-use').click()
    await expect(local.getByTestId('local-added')).toContainText('Added Ollama: qwen3-coder:30b')
    const row = page.locator('[data-testid="account-row"]', { hasText: 'Ollama: qwen3-coder:30b' })
    await expect(row).toContainText('Ollama on this Mac · qwen3-coder:30b · no cost')
    await shot(page, 'local-models-account.png')

    // A bot on it answers from the local model, and the turn costs nothing.
    const account = rpc<Row[]>('account.list').find((a) => a.provider === 'ollama')
    rpc('bot.update', { id: bot.id, account: account?.name })
    await page.keyboard.press('Escape')
    await page.locator('[data-testid="bot-row"][data-bot="Local"]').click()
    await say(page, '[[api:qwen3-coder:30b]]')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('api 200: local pong')
    const used = rpc<{ source: string; cost_usd: number }[]>('usage.list', { from: 0 })
    expect(used).toMatchObject([{ source: 'local', cost_usd: 0 }])
  } finally {
    await t.close()
    ollama.close()
  }
})
