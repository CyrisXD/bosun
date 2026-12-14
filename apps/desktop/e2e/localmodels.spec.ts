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

test('a model served on this Mac is a model source by itself, picked in the run menu, and costs nothing', async () => {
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
    const bot = rpc<Row & { source: string | null }>('bot.create', { name: 'Local', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="agents"]').click()
    // Found by itself: a source under the agents, nothing to add.
    const sources = page.getByTestId('model-sources')
    const ollamaRow = sources.locator('[data-testid="model-source"][data-kind="local"][data-id="ollama"]')
    await expect(ollamaRow).toContainText('Ollama on this Mac')
    await expect(ollamaRow.getByTestId('model-source-detail')).toHaveText('Running · 2 models')
    // Splash is there but not answering: it can be started (never from a test, which says so).
    const splashRow = sources.locator('[data-testid="model-source"][data-id="splash"]')
    await expect(splashRow.getByTestId('model-source-detail')).toHaveText('Installed, not running')
    await expect(splashRow.getByTestId('model-source-start')).toBeVisible()
    await shot(page, 'local-models.png')
    await page.keyboard.press('Escape')

    // The run menu groups the models by where they run; the Mac's come with their context.
    await page.locator('[data-testid="bot-row"][data-bot="Local"]').click()
    await page.getByTestId('quick-run').click()
    const menu = page.getByTestId('quick-run-menu')
    await expect(menu.getByTestId('quick-model-group')).toHaveText(['Claude subscription', 'On this Mac · Ollama'])
    const qwen = menu.locator('[data-model="qwen3-coder:30b"][data-source="ollama"]')
    await expect(qwen).toContainText(/\d+K context/)
    await shot(page, 'run-picker-groups.png')
    // Tabs narrow the list to one kind of place before searching.
    const tabs = menu.getByTestId('quick-model-tabs').getByRole('tab')
    await expect(tabs).toHaveText(['All', 'Sign-in', 'This Mac'])
    await menu.locator('[data-tab="local"]').click()
    await expect(menu.locator('[data-tab="local"]')).toHaveAttribute('aria-selected', 'true')
    await expect(menu.getByTestId('quick-model-group')).toHaveText(['On this Mac · Ollama'])
    await menu.locator('[data-tab="local"]').press('ArrowLeft')
    await expect(menu.locator('[data-tab="signin"]')).toBeFocused()
    await expect(menu.getByTestId('quick-model-group')).toHaveText(['Claude subscription'])
    await menu.locator('[data-tab="signin"]').press('ArrowRight')
    for (const theme of ['light', 'dark']) {
      await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme)
      await page.waitForTimeout(300)
      await shot(page, `run-picker-tabs-${theme}.png`)
    }
    await qwen.click()
    await expect.poll(() => rpc<Row & { source: string | null }>('bot.get', { id: bot.id })).toMatchObject({ source: 'ollama', model: 'qwen3-coder:30b' })
    await expect(page.getByTestId('quick-run')).toHaveAttribute('data-source', 'ollama')
    // Where it runs is on the chip, not only in a tooltip.
    await expect(page.getByTestId('quick-run').getByTestId('run-source')).toHaveText('Ollama on this Mac')
    await page.keyboard.press('Escape')

    // A bot on it answers from the local model, and the turn costs nothing.
    await say(page, '[[api:qwen3-coder:30b]]')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('api 200: local pong')
    const used = rpc<{ source: string; cost_usd: number }[]>('usage.list', { from: 0 })
    expect(used).toMatchObject([{ source: 'local', cost_usd: 0 }])

    // Settings says who uses it.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="agents"]').click()
    await expect(ollamaRow.getByTestId('model-source-detail')).toHaveText('Running · 2 models · used by Local')
  } finally {
    await t.close()
    ollama.close()
  }
})
