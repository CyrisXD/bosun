import { expect, test } from '@playwright/test'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, ROOT, shot } from './helpers'

const FAKE = join(ROOT, 'target/debug/bosun-fake-harness')
interface Item {
  id: string
  name: string
  assign: string
  bot_ids: string[]
  health: string
  tokens: number
  mcp: { headers: { vault: string; value: string }[]; env: { vault: string; value: string }[] } | null
}

test('the Library: skills written, imported and given; MCP servers pasted, kept in the vault and tested; tools', async () => {
  test.setTimeout(90_000)
  const src = mkdtempSync(join(tmpdir(), 'bosun-e2e-skills-'))
  mkdirSync(join(src, 'triage'))
  writeFileSync(join(src, 'triage/SKILL.md'), '---\nname: triage\ndescription: Sort new issues by how much they hurt.\n---\n\n# Triage\n')
  const t = await launch()
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const scout = rpc<{ id: string }>('bot.create', { name: 'Scout', colour: '#a78bfa', kind: 'personal' })
    const items = (kind: string): Item[] => rpc<Item[]>('library.list', { kind })

    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="skills"]').click()
    await expect(page.getByTestId('library-empty')).toBeVisible()

    // A new skill: written from a name, opened beside the list, edited and saved.
    await page.getByTestId('library-add').click()
    await page.getByTestId('skill-new-name').fill('Deploy notes')
    await page.getByTestId('skill-create').click()
    const detail = page.getByTestId('library-detail')
    await expect(detail).toHaveAttribute('data-name', 'deploy-notes')
    await expect(page.getByTestId('library-list')).toBeVisible()
    await page.getByTestId('skill-text').fill('---\nname: deploy-notes\ndescription: Ship a release: tag, build, upload.\n---\n\n# Deploy\n\nRun **the release script**.\n')
    await page.getByTestId('skill-save').click()
    await expect(page.locator('[data-testid="library-row"][data-name="deploy-notes"]')).toContainText('Ship a release: tag, build, upload.')
    await page.getByTestId('skill-preview-tab').click()
    await expect(page.getByTestId('skill-preview').locator('strong')).toHaveText('the release script')

    // Used by: all bots, then some, one switch at a time.
    await detail.locator('[data-assign="all"]').click()
    await expect.poll(() => items('skill')[0]?.assign).toBe('all')
    await detail.locator('[data-assign="some"]').click()
    await expect(page.locator('[data-testid="used-by-bot"][data-bot="Scout"]')).toBeVisible()
    await page.locator('[data-testid="used-by-bot"][data-bot="Scout"] input').uncheck()
    await expect.poll(() => items('skill')[0]).toMatchObject({ assign: 'some' })
    await expect.poll(() => items('skill')[0]!.bot_ids.includes(scout.id)).toBe(false)
    expect(items('skill')[0]!.bot_ids).toContain(atlas.id)
    await shot(page, 'library-skills.png')

    // Import a folder of skills; search finds it.
    await page.getByTestId('library-add').click()
    await page.getByTestId('skill-import-source').fill(src)
    await page.getByTestId('skill-import').click()
    await expect(page.getByTestId('skill-import-note')).toHaveText('Added triage.')
    await expect(page.getByTestId('library-row')).toHaveCount(2)
    await page.getByTestId('library-search').fill('issues')
    await expect(page.getByTestId('library-row')).toHaveText([/triage/])
    await page.getByTestId('library-search').fill('')
    // The bot filter shows what one bot has.
    await page.getByTestId('library-bot-filter').selectOption({ label: 'Atlas' })
    await expect(page.getByTestId('library-row')).toHaveCount(1)
    await page.getByTestId('library-bot-filter').selectOption({ label: 'All agents' })

    // Narrow: the open item covers the list, with Back.
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1000, 820))
    await expect(page.getByTestId('library-list')).toBeHidden()
    await page.getByTestId('library-back').click()
    await page.locator('[data-testid="library-row"][data-name="triage"]').click()
    await expect(page.getByTestId('library-list')).toBeHidden()
    await expect(page.getByTestId('library-detail')).toHaveAttribute('data-name', 'triage')
    await expect(page.getByTestId('library-back')).toHaveText('All skills')
    await expect(page.getByTestId('skill-text')).toBeVisible()
    await shot(page, 'library-narrow.png')
    await page.getByTestId('library-back').click()
    await expect(page.getByTestId('library-list')).toBeVisible()
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    await expect(page.getByTestId('library-back')).toHaveCount(0)

    // Delete is asked in place.
    await page.locator('[data-testid="library-row"][data-name="triage"]').click()
    await page.getByTestId('library-delete').click()
    await expect(page.getByTestId('library-delete-ask')).toContainText('Delete triage?')
    await page.getByTestId('library-delete-cancel').click()
    expect(items('skill')).toHaveLength(2)
    await page.getByTestId('library-delete').click()
    await page.getByTestId('library-delete-confirm').click()
    await expect(page.getByTestId('library-row')).toHaveCount(1)
    expect(items('skill')).toHaveLength(1)

    // MCP servers: the setup text is pasted, the token goes to the vault, the test reaches the
    // server with it and measures what its tools cost.
    const nurb = createServer((req, res) => {
      let body = ''
      req.on('data', (c) => (body += c))
      req.on('end', () => {
        if (req.headers.authorization !== 'Bearer fake-nurb-token') return void res.writeHead(401).end()
        const msg = JSON.parse(body || '{}') as { id?: number; method?: string }
        const result = msg.method === 'initialize' ? { serverInfo: { name: 'nurb' }, capabilities: {} } : { tools: [{ name: 'build_part' }] }
        res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ jsonrpc: '2.0', id: msg.id ?? null, result }))
      })
    })
    await new Promise<void>((done) => nurb.listen(0, '127.0.0.1', done))
    const nurbUrl = `http://127.0.0.1:${(nurb.address() as AddressInfo).port}/mcp`
    await page.locator('[data-settings-tab="mcp"]').click()
    await expect(page.getByTestId('library-empty')).toBeVisible()
    await page.getByTestId('library-add').click()
    await page.getByTestId('connector-manual').click()
    await page.getByTestId('mcp-paste').fill(`claude mcp add --transport http --scope user nurb ${nurbUrl} --header "Authorization: Bearer fake-nurb-token"`)
    await expect(page.getByTestId('mcp-paste-note')).toHaveText('Read a URL server with 1 header; the secret goes in the vault.')
    await expect(page.getByTestId('mcp-name')).toHaveValue('nurb')
    await expect(page.getByTestId('mcp-var-secret')).toHaveAttribute('aria-pressed', 'true')
    await shot(page, 'library-mcp-paste.png')
    await page.getByTestId('mcp-save').click()
    await expect(page.getByTestId('library-detail')).toHaveAttribute('data-name', 'nurb')
    const kept = JSON.stringify(items('mcp')[0])
    expect(kept).toContain('"vault":"')
    expect(kept).not.toContain('fake-nurb-token')
    // Its form shows the kept secret as kept, not its value.
    await expect(page.getByTestId('mcp-var-value')).toHaveValue('')
    await expect(page.getByTestId('mcp-var-value')).toHaveAttribute('placeholder', 'Kept in the vault. Type to replace it.')
    await page.getByTestId('mcp-test').click()
    await expect(page.getByTestId('mcp-result')).toContainText('Connected to nurb: 1 tool (build_part)')
    await expect.poll(() => items('mcp')[0]?.health).toBe('ok')
    expect(items('mcp')[0]!.tokens).toBeGreaterThan(0)
    await expect(page.locator('[data-testid="library-row"][data-name="nurb"] [data-testid="health"]')).toHaveAttribute('data-health', 'ok')
    nurb.close()
    await page.locator('[data-assign="all"]').click()
    await shot(page, 'library-mcp.png')

    // A command server; "bosun" is Bosun's own name and refused.
    await page.getByTestId('library-add').click()
    await page.getByTestId('connector-manual').click()
    const form = page.getByTestId('mcp-form').first()
    await form.getByTestId('mcp-name').fill('bosun')
    await form.getByTestId('mcp-target').fill(`${FAKE} --mcp-server`)
    await form.getByTestId('mcp-save').click()
    await expect(form.getByTestId('mcp-error')).toContainText('bosun')
    await form.getByTestId('mcp-name').fill('notes')
    await form.getByTestId('mcp-save').click()
    await expect(page.getByTestId('library-row')).toHaveCount(2)

    // Tools: the image tool is a library item, and its install page sits under the list.
    await page.locator('[data-settings-tab="tools"]').click()
    await expect(page.locator('[data-testid="library-row"][data-name="Image generation"]')).toBeVisible()
    await expect(page.locator('[data-testid="local-tool"][data-tool="images"]')).toBeVisible()
    await shot(page, 'library-tools.png')
    // Bosun's own tools are here too, on for every bot until switched off for one.
    await page.locator('[data-testid="library-row"][data-name="Agent Browser"]').click()
    await expect(page.getByTestId('library-detail')).toHaveAttribute('data-name', 'Agent Browser')
    await expect(page.getByTestId('builtin-tools')).toContainText('browser_open')
    await expect(page.getByTestId('library-detail')).toContainText('Built into Bosun')
    await page.locator('[data-assign="some"]').click()
    await page.locator('[data-testid="used-by-bot"][data-bot="Atlas"] input').uncheck()
    await expect.poll(() => items('tool').find((i) => i.id === 'builtin:browser')!.bot_ids).not.toContain(atlas.id)
    await expect(page.getByTestId('library-delete')).toHaveCount(0)
    await shot(page, 'library-builtin.png')
    await page.getByTestId('settings-close').click()

    // A agent's own section: switches for what it has, and more from the Library.
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await openSection(page, 'skills')
    await expect(page.getByTestId('bot-library-item')).toHaveCount(2)
    // Its built-in tools, the browser switched off above; switched back on from here.
    await expect(page.getByTestId('bot-builtin-item')).toHaveCount(7)
    const browser = page.locator('[data-testid="bot-builtin-item"][data-name="Agent Browser"] input')
    await expect(browser).not.toBeChecked()
    await browser.check()
    await expect.poll(() => items('tool').find((i) => i.id === 'builtin:browser')!.assign).toBe('all')
    await page.locator('[data-testid="bot-library-item"][data-name="nurb"] [data-testid="bot-library-toggle"]').uncheck()
    await expect.poll(() => items('mcp').find((i) => i.name === 'nurb')).toMatchObject({ assign: 'some' })
    expect(items('mcp').find((i) => i.name === 'nurb')!.bot_ids).not.toContain(atlas.id)
    expect(items('mcp').find((i) => i.name === 'nurb')!.bot_ids).toContain(scout.id)
    await page.getByTestId('library-picker-open').click()
    await page.getByTestId('library-picker-search').fill('notes')
    await page.locator('[data-testid="library-picker-item"][data-name="notes"]').click()
    await expect.poll(() => items('mcp').find((i) => i.name === 'notes')!.bot_ids).toEqual([atlas.id])
    await expect(page.locator('[data-testid="bot-library-item"][data-name="notes"] [data-testid="bot-library-toggle"]')).toBeChecked()
    // The switch eases over 180 ms.
    if (process.env.BOSUN_SHOTS) await page.waitForTimeout(300)
    await shot(page, 'library-bot-section.png')
    // Open in Library goes to the item.
    await page.locator('[data-testid="bot-library-item"][data-name="deploy-notes"] [data-testid="bot-library-open"]').click()
    await expect(page.getByTestId('settings')).toHaveAttribute('data-tab', 'skills')
    await expect(page.getByTestId('library-detail')).toHaveAttribute('data-name', 'deploy-notes')
  } finally {
    await t.close()
    rmSync(src, { recursive: true, force: true })
  }
})
