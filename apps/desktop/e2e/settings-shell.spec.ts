import { type Page, expect, test } from '@playwright/test'
import { join } from 'node:path'
import { INDEX, PAGES, settingKey } from '../src/renderer/src/lib/settingsIndex'
import { launch, ROOT, shot } from './helpers'

const FAKE = join(ROOT, 'target/debug/bosun-fake-harness')

/** The same screen in both themes. */
async function themed(page: Page, name: string): Promise<void> {
  for (const theme of ['dark', 'light']) {
    await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme)
    await page.waitForTimeout(250)
    await shot(page, `${name}-${theme}.png`)
  }
  await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
}

test('the app Settings shell: grouped nav, the page beside it, search that jumps to a row, a menu button when narrow', async () => {
  test.setTimeout(120_000)
  const t = await launch()
  const { app, page, rpc } = t
  const size = (w: number, h: number) => app.evaluate(({ BrowserWindow }, [w, h]) => BrowserWindow.getAllWindows()[0]!.setSize(w!, h!), [w, h])
  try {
    await size(1280, 820)
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('bot.create', { name: 'Scout', colour: '#a78bfa', kind: 'personal' })
    const deploy = rpc<{ id: string }>('library.skill.write', { name: 'deploy', text: '---\nname: deploy\ndescription: Ship a release: tag, build, upload, announce.\n---\n\n# Deploy\n' })
    rpc('library.skill.write', { name: 'triage', text: '---\nname: triage\ndescription: Sort new issues by how much they hurt.\n---\n\n# Triage\n' })
    rpc('library.toggle', { id: deploy.id, bot_id: atlas.id, on: true })
    rpc('library.mcp.add', { server: { name: 'notes', command: `${FAKE} --mcp-server`, url: '', enabled: true, headers: [], env: [] } })
    rpc('vault.add', { kind: 'api_key', name: 'Echo key', origin: 'http://127.0.0.1:9', secret: 'fake-secret' })

    await page.getByTestId('open-settings').click()
    const settings = page.getByTestId('settings')
    await expect(settings).toHaveAttribute('data-tab', 'general')

    // Small group headings over the pages; Usage is a link at the foot.
    await expect(settings.getByTestId('settings-nav-group').locator('h3')).toHaveText(['App', 'Library', 'Models', 'Security', 'Machines'])
    await expect(settings.locator('[data-settings-tab]')).toHaveCount(PAGES.filter((p) => !p.link).length)
    await expect(settings.getByTestId('settings-open-usage')).toHaveText('Usage and budgets')

    // The page sits right beside the nav, not centred in the space left over: 720 px for forms,
    // up to 1100 for the Library.
    const aside = (await settings.getByTestId('settings-aside').boundingBox())!
    const pageBox = async () => (await settings.getByTestId('settings-page').boundingBox())!
    expect((await pageBox()).x).toBeLessThanOrEqual(aside.x + aside.width + 1)
    expect((await pageBox()).width).toBeLessThanOrEqual(800)
    await themed(page, 'settings-shell-1280')
    await settings.locator('[data-settings-tab="skills"]').click()
    expect((await pageBox()).width).toBeGreaterThan(900)
    // Beside the list there is room for an item, so the first one is open.
    await expect(settings.getByTestId('library-detail')).toHaveAttribute('data-name', 'deploy')
    await expect(settings.locator('[data-testid="library-row"][data-name="deploy"]')).toContainText('Atlas')
    await themed(page, 'settings-shell-library-1280')

    // Search finds a setting by name, opens its page, scrolls to the row and rings it once.
    const search = settings.getByTestId('settings-search')
    await search.fill('demo')
    await expect(settings.getByTestId('settings-search-result')).toHaveText([/Demo mode/])
    await themed(page, 'settings-shell-search')
    await search.press('Enter')
    await expect(settings).toHaveAttribute('data-tab', 'general')
    await expect(settings.locator('[data-setting="demo-mode"]')).toHaveAttribute('data-ringed', '1')
    await expect(search).toHaveValue('')
    // Other words find it too; a page matches by its own name.
    await search.fill('qr code')
    await settings.getByTestId('settings-search-result').first().click()
    await expect(settings).toHaveAttribute('data-tab', 'devices')
    await expect(settings.locator('[data-setting="pair-a-phone-or-another-computer"]')).toHaveAttribute('data-ringed', '1')
    await search.fill('nothing like this')
    await expect(settings.getByTestId('settings-search-none')).toBeVisible()
    // Esc clears the search first; the page stays open.
    await search.press('Escape')
    await expect(search).toHaveValue('')
    await expect(settings).toBeVisible()

    // Every setting the search knows is on its page, where the search says.
    for (const e of INDEX) {
      const pg = PAGES.find((p) => p.id === e.page)!
      if (pg.link) continue
      await settings.locator(`[data-settings-tab="${e.page}"]`).click()
      const key = e.anchor ?? settingKey(e.label)
      if (key) await expect(settings.locator(`[data-setting="${key}"]`).first(), `${e.page}: ${e.label}`).toBeAttached()
    }

    // Vault: delete is asked in place.
    await settings.locator('[data-settings-tab="vault"]').click()
    await settings.getByTestId('vault-delete').click()
    await expect(settings.getByTestId('vault-delete-ask')).toContainText('Delete Echo key?')
    await settings.getByTestId('vault-delete-cancel').click()
    await expect(settings.getByTestId('vault-entry')).toHaveCount(1)

    // Wide windows: the same column widths.
    await size(1800, 1000)
    await settings.locator('[data-settings-tab="general"]').click()
    expect((await pageBox()).width).toBeLessThanOrEqual(800)
    await themed(page, 'settings-shell-1800')
    await settings.locator('[data-settings-tab="mcp"]').click()
    expect((await pageBox()).width).toBeLessThanOrEqual(1180)
    await themed(page, 'settings-shell-library-1800')

    // Narrow: the nav folds into a menu button at the top left and the page takes the width.
    // (The app window stops at 920 px today; a narrower one is allowed here to reach the fold.)
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setMinimumSize(600, 500))
    await size(860, 760)
    await expect(settings).toHaveAttribute('data-narrow', 'true')
    await expect(settings.getByTestId('settings-aside')).toHaveCount(0)
    const menu = settings.getByTestId('settings-menu')
    await expect(menu).toBeVisible()
    const view = page.viewportSize() ?? (await page.evaluate(() => ({ width: window.innerWidth, height: window.innerHeight })))
    expect((await pageBox()).x).toBeLessThan(4)
    expect((await pageBox()).width).toBeGreaterThan(view.width - 20)
    await themed(page, 'settings-shell-library-900')
    await menu.click()
    await expect(settings.getByTestId('settings-aside')).toBeVisible()
    await themed(page, 'settings-shell-menu-900')
    // Esc closes the menu, not Settings.
    await page.keyboard.press('Escape')
    await expect(settings.getByTestId('settings-aside')).toHaveCount(0)
    await expect(settings).toBeVisible()
    await menu.click()
    await settings.locator('[data-settings-tab="general"]').click()
    await expect(settings.getByTestId('settings-aside')).toHaveCount(0)
    await expect(settings.getByTestId('app-settings-title')).toHaveText('General')
    await themed(page, 'settings-shell-900')
    // Search works from the menu too.
    await menu.click()
    await settings.getByTestId('settings-search').fill('theme')
    await settings.getByTestId('settings-search').press('Enter')
    await expect(settings).toHaveAttribute('data-tab', 'appearance')
    await expect(settings.getByTestId('settings-aside')).toHaveCount(0)

    // Back to a normal window: the nav is back; Usage opens the usage view; Esc closes Settings.
    await size(1280, 820)
    await expect(settings.getByTestId('settings-aside')).toBeVisible()
    await settings.getByTestId('settings-open-usage').click()
    await expect(page.getByTestId('usage')).toBeVisible()
    await page.keyboard.press('Escape')
    await page.keyboard.press('ControlOrMeta+,')
    await expect(settings).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(settings).toHaveCount(0)
  } finally {
    await t.close()
  }
})

test('a bot\'s long editors open in a sheet over the chat, and folds have one-line summaries to show', async () => {
  const t = await launch()
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1280, 820))
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal', instructions: '# Job\n\nKeep **short** notes.' })
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await page.getByTestId('tab-settings').click()
    const list = (await page.getByTestId('settings-picker').isVisible()) ? page.getByTestId('settings-picker') : page.getByTestId('settings-nav')
    await list.locator('[data-section="instructions"]').click()
    await expect(page.getByTestId('instructions-peek').locator('h1')).toHaveText('Job')
    await page.getByTestId('instructions-edit').click()
    const sheet = page.getByTestId('settings-sheet')
    await expect(sheet).toBeVisible()
    await expect(sheet).toContainText('Atlas')
    await expect(page.getByTestId('bot-instructions')).toHaveValue('# Job\n\nKeep **short** notes.')
    await themed(page, 'settings-sheet-instructions')
    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)
    await list.locator('[data-section="routines"]').click()
    await page.getByTestId('routine-new').click()
    await expect(sheet).toHaveAttribute('data-sheet', 'New routine')
    await themed(page, 'settings-sheet-routine')
    await page.getByTestId('routine-cancel').click()
    await expect(sheet).toHaveCount(0)
  } finally {
    await t.close()
  }
})
