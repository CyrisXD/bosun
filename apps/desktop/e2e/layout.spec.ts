import { type Locator, type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, say, shot, type Launched } from './helpers'

function makeRepo(): string {
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-layout-')))
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')
  return repo
}

/** The sidebar's list, top to bottom: folders, section labels and rows. */
const listing = (page: Page): Promise<string[]> =>
  page.getByTestId('sidebar-list').locator('[data-testid="folder-row"], h2, [data-testid="project-row"], [data-testid="bot-row"]').evaluateAll((els) =>
    els.map((e) => (e.matches('h2') ? `# ${e.textContent?.trim()}` : e.matches('[data-testid="folder-row"]') ? `> ${e.getAttribute('data-folder')}` : (e.getAttribute('data-project') ?? e.getAttribute('data-bot') ?? ''))),
  )
const botRow = (page: Page, name: string): Locator => page.locator(`[data-testid="bot-row"][data-bot="${name}"]`)
const folderRow = (page: Page, name: string): Locator => page.locator(`[data-testid="folder-row"][data-folder="${name}"]`)
const menu = (page: Page, id: string): Locator => page.locator(`[data-menu="${id}"]`)

/** Pick a row up and let it go on something that may only show while it is carried. */
async function carry(page: Page, from: Locator, to: Locator): Promise<void> {
  const a = (await from.boundingBox())!
  await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2)
  await page.mouse.down()
  await page.mouse.move(a.x + a.width / 2 + 6, a.y + a.height / 2 + 6, { steps: 3 })
  await expect(to).toBeVisible()
  const b = (await to.boundingBox())!
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 5 })
  await page.mouse.up()
}

test('the chat stays in the middle; the right panel has the tabs; both side columns resize', async () => {
  const repo = makeRepo()
  let t: Launched = await launch()
  try {
    let { page, rpc } = t
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    const panel = page.getByTestId('panel')
    const chat = page.getByTestId('chat')

    // A project: four sections one under the other, the overview open, and the chat is there
    // beside every one of them.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(panel.locator('[data-testid^="tab-"]')).toHaveText(['Overview', 'Browser', 'Source control', 'Settings'])
    await expect(page.getByTestId('tab-overview')).toHaveAttribute('aria-expanded', 'true')
    await expect(panel).toHaveAttribute('data-kind', 'project')
    for (const [tab, kind] of [['browser', 'browser'], ['source', 'source'], ['settings', 'settings'], ['overview', 'project']] as const) {
      await page.getByTestId(`tab-${tab}`).click()
      await expect(panel).toHaveAttribute('data-kind', kind)
      await expect(chat).toBeVisible()
      await expect(page.getByTestId('composer')).toBeVisible()
      await expect(page.getByTestId('chat-title')).toHaveText('Harbor')
    }
    // The chat works while a tab is open beside it.
    await page.getByTestId('tab-source').click()
    await say(page, 'hello there')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toBeVisible()
    await expect(panel.getByTestId('source-control')).toBeVisible()
    await shot(page, 'layout-source-tab.png')
    await page.getByTestId('tab-overview').click()
    await expect(panel.getByTestId('project-overview')).toBeVisible()
    await shot(page, 'layout-overview-tab.png')

    // An open section's header folds it back to the overview.
    await page.getByTestId('tab-source').click()
    await page.getByTestId('tab-source').click()
    await expect(page.getByTestId('tab-overview')).toHaveAttribute('aria-expanded', 'true')

    // A bot that is not a project has Overview and Settings. Opening another chat or project
    // opens its overview.
    await botRow(page, 'Atlas').click()
    await expect(panel.locator('[data-testid^="tab-"]')).toHaveText(['Overview', 'Settings'])
    await expect(panel).toHaveAttribute('data-kind', 'personal')
    await shot(page, 'layout-bot-overview.png')
    await page.getByTestId('tab-settings').click()
    await expect(panel.getByTestId('bot-settings-page')).toBeVisible()
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(panel).toHaveAttribute('data-kind', 'project')
    await page.getByTestId('tab-settings').click()
    await expect(panel.getByTestId('project-settings')).toBeVisible()
    await shot(page, 'layout-settings-tab.png')

    // Closing the panel leaves the chat alone; a tab asked for opens it again.
    await page.getByTestId('toggle-panel').click()
    await expect(panel).toHaveCount(0)
    await expect(chat).toBeVisible()
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click({ button: 'right' })
    await menu(page, 'open-source').click()
    await expect(panel).toHaveAttribute('data-kind', 'source')

    // One width for every tab: switching tabs never moves the panel's edge or the chat's.
    const width = async (el: Locator): Promise<number> => Math.round((await el.boundingBox())?.width ?? 0)
    const tabs = ['overview', 'browser', 'source', 'settings'] as const
    const widths = async (): Promise<number[]> => {
      const seen: number[] = []
      for (const tab of tabs) {
        await page.getByTestId(`tab-${tab}`).click()
        await expect(page.getByTestId(`tab-${tab}`)).toHaveAttribute('aria-expanded', 'true')
        seen.push(await width(panel), await width(chat))
      }
      return seen
    }
    const chatWidth = await width(chat)
    expect(await widths()).toEqual(tabs.flatMap(() => [420, chatWidth]))
    // Dragged wider on one tab, it is that wide on all of them, and for a bot that is not a project.
    const pull = async (dx: number): Promise<void> => {
      const box = (await page.getByTestId('panel-resize').boundingBox())!
      const y = box.y + box.height / 2
      await page.mouse.move(box.x + box.width / 2, y)
      await page.mouse.down()
      await page.mouse.move(box.x + box.width / 2 + dx, y, { steps: 4 })
      await page.mouse.up()
    }
    await page.getByTestId('tab-source').click()
    await pull(-140)
    expect(await widths()).toEqual(tabs.flatMap(() => [560, chatWidth - 140]))
    // Wide enough for the list of sections beside the page: the picker is gone and the page has its title.
    await expect(page.getByTestId('settings-picker')).toBeHidden()
    await expect(page.getByTestId('settings-nav')).toBeVisible()
    await expect(page.getByTestId('settings-title')).toBeVisible()
    await shot(page, 'panel-wide-settings.png')
    await botRow(page, 'Atlas').click()
    expect(await width(panel)).toBe(560)
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    // At its narrowest every tab still fits: nothing runs off the side.
    const spill = (): Promise<string[]> =>
      panel.evaluate((el) => {
        const box = el.getBoundingClientRect()
        return [...el.querySelectorAll('*')]
          .filter((e) => {
            // The strip of settings tabs scrolls sideways: its tabs may sit past the edge, the strip may not.
            if (!e.getClientRects().length || e.closest('pre, .cm-editor') || e.parentElement?.closest('[data-testid="settings-picker"]')) return false
            const r = e.getBoundingClientRect()
            return r.width > 0 && (r.right > box.right + 0.5 || r.left < box.left - 3.5)
          })
          .slice(0, 5)
          .map((e) => `${e.tagName.toLowerCase()}[${e.getAttribute('data-testid') ?? ''}] ${(e.textContent ?? '').trim().slice(0, 40)}`)
      })
    await pull(400)
    for (const tab of tabs) {
      await page.getByTestId(`tab-${tab}`).click()
      expect(await width(panel)).toBe(300)
      // Nothing is drawn past the panel's edges, and the tab strip fits.
      expect(await spill(), tab).toEqual([])
      if (tab !== 'settings') {
        await shot(page, `panel-narrow-${tab}.png`)
        continue
      }
      // Narrow: a strip of tabs names the section, so there is no list and no second title.
      await expect(page.getByTestId('settings-picker')).toBeVisible()
      await expect(page.getByTestId('settings-nav')).toBeHidden()
      await expect(page.getByTestId('settings-title')).toBeHidden()
      // Every settings section fits too.
      const sections = await panel.locator('[data-testid="settings-nav"] [data-section]').evaluateAll((els) => els.map((e) => e.getAttribute('data-section') ?? ''))
      expect(sections.length).toBeGreaterThan(8)
      for (const id of sections) {
        await openSection(page, id)
        expect(await spill(), `settings: ${id}`).toEqual([])
      }
      await openSection(page, 'project')
      await shot(page, `panel-narrow-${tab}.png`)
    }
    await pull(-160)
    await page.getByTestId('tab-overview').click()

    // The left column drags like the right one: 220 to 440 px.
    const side = page.getByTestId('sidebar')
    const drag = async (dx: number): Promise<void> => {
      const box = (await page.getByTestId('sidebar-resize').boundingBox())!
      const y = box.y + box.height / 2
      await page.mouse.move(box.x + box.width / 2, y)
      await page.mouse.down()
      await page.mouse.move(box.x + box.width / 2 + dx, y, { steps: 4 })
      await page.mouse.up()
    }
    expect(await width(side)).toBe(272)
    await drag(60)
    expect(await width(side)).toBe(332)
    await drag(600)
    expect(await width(side)).toBe(440)
    await drag(-900)
    expect(await width(side)).toBe(220)
    await drag(80)
    expect(await width(side)).toBe(300)
    // The chat never gets squeezed out.
    expect(await width(chat)).toBeGreaterThanOrEqual(380)

    // Quit and start again: the widths are as they were left.
    expect(await width(panel)).toBe(460)
    t = await t.restart()
    ;({ page, rpc } = t)
    expect(await width(page.getByTestId('sidebar'))).toBe(300)
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    expect(await width(page.getByTestId('panel'))).toBe(460)
    await page.getByTestId('tab-source').click()
    expect(await width(page.getByTestId('panel'))).toBe(460)
  } finally {
    await t.close()
  }
})

test('folders, sorts and right-click menus in the sidebar; a row that needs the owner says so', async () => {
  const repo = makeRepo()
  let t: Launched = await launch()
  try {
    let { page, rpc } = t
    // Made in this order, so "Recent" lists the newest first: Zed, Juno, Atlas.
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('bot.create', { name: 'Juno', colour: '#ff7ab6', kind: 'personal' })
    rpc('bot.create', { name: 'Zed', colour: '#2fd9c4', kind: 'personal' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await expect(botRow(page, 'Zed')).toBeVisible()

    // ---- sorts ----
    await page.getByTestId('sort-menu').click()
    await page.locator('[data-sort="name"]').click()
    expect(await listing(page)).toEqual(['# Projects', 'Harbor', '# Bots', 'Atlas', 'Juno', 'Zed'])

    // ---- a folder: the name is needed and must be new ----
    await page.getByTestId('new-menu').click()
    await page.getByTestId('new-folder').click()
    const dialog = page.getByTestId('folder-dialog')
    await page.getByTestId('folder-submit').click()
    await expect(page.getByTestId('folder-error')).toHaveText('Give the folder a name.')
    await page.getByTestId('folder-name').fill('Work')
    await page.getByTestId('folder-submit').click()
    await expect(dialog).toHaveCount(0)
    await expect(folderRow(page, 'Work')).toHaveAttribute('data-open', 'true')
    await expect(page.getByTestId('folder-empty')).toBeVisible()
    // The list's own right-click menu makes one too.
    await page.getByTestId('sidebar-list').click({ button: 'right', position: { x: 40, y: 560 } })
    await expect(menu(page, 'sort-by')).toBeVisible()
    await menu(page, 'new-folder').click()
    await page.getByTestId('folder-name').fill('work')
    await page.getByTestId('folder-submit').click()
    await expect(page.getByTestId('folder-error')).toHaveText('There is already a folder with that name.')
    await page.getByTestId('folder-name').fill('Later')
    await page.getByTestId('folder-name').press('Enter')
    await expect(folderRow(page, 'Later')).toBeVisible()

    // ---- move by menu, and by dragging ----
    await botRow(page, 'Atlas').click({ button: 'right' })
    await menu(page, 'move-to-folder').hover()
    await menu(page, 'folder-Work').click()
    expect(await listing(page)).toEqual(['> Later', '> Work', 'Atlas', '# Projects', 'Harbor', '# Bots', 'Juno', 'Zed'])
    await botRow(page, 'Juno').dragTo(folderRow(page, 'Work'))
    expect(await listing(page)).toEqual(['> Later', '> Work', 'Atlas', 'Juno', '# Projects', 'Harbor', '# Bots', 'Zed'])
    // A project goes in a folder like any bot. "New folder…" from a row puts the row in it.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click({ button: 'right' })
    await menu(page, 'move-to-folder').hover()
    await menu(page, 'folder-new').click()
    await page.getByTestId('folder-name').fill('Clients')
    await page.getByTestId('folder-submit').click()
    expect(await listing(page)).toEqual(['> Clients', 'Harbor', '> Later', '> Work', 'Atlas', 'Juno', '# Bots', 'Zed'])
    await shot(page, 'sidebar-folders.png')
    // Dragged out again: a place to drop shows while a row from a folder is carried.
    await carry(page, botRow(page, 'Juno'), page.getByTestId('drop-loose'))
    expect(await listing(page)).toEqual(['> Clients', 'Harbor', '> Later', '> Work', 'Atlas', '# Bots', 'Juno', 'Zed'])
    await expect(page.getByTestId('drop-loose')).toHaveCount(0)

    // ---- needs you: the row, its face, and the folder when it is folded ----
    const atlasRow = page.locator('[data-testid="side-row"]').filter({ has: botRow(page, 'Atlas') })
    await expect(atlasRow).toHaveAttribute('data-needs', 'false')
    await expect(atlasRow.locator('svg[data-state]')).toHaveAttribute('data-state', 'idle')
    rpc('item.add', { bot_id: atlas.id, title: 'Renew the domain', status: 'needs_you' })
    await expect(atlasRow).toHaveAttribute('data-needs', 'true')
    await expect(atlasRow.locator('svg[data-state]')).toHaveAttribute('data-state', 'confused')
    await expect(atlasRow.getByTestId('row-line')).toHaveText('Renew the domain')
    await expect(atlasRow.getByTestId('needs-badge')).toHaveText('1')
    await expect(page.getByTestId('folder-needs')).toHaveCount(0)
    // The face turns amber over a moment.
    if (process.env.BOSUN_SHOTS) await page.waitForTimeout(1500)
    await shot(page, 'sidebar-needs-you.png')
    await folderRow(page, 'Work').getByTestId('folder-toggle').click()
    await expect(folderRow(page, 'Work')).toHaveAttribute('data-open', 'false')
    await expect(botRow(page, 'Atlas')).toHaveCount(0)
    await expect(folderRow(page, 'Work').getByTestId('folder-needs')).toBeVisible()
    await folderRow(page, 'Work').getByTestId('folder-toggle').click()
    await expect(botRow(page, 'Atlas')).toBeVisible()

    // ---- Manual: rows and folders go where they are dropped ----
    await page.getByTestId('sort-menu').click()
    await page.locator('[data-sort="manual"]').click()
    await botRow(page, 'Zed').dragTo(botRow(page, 'Juno'))
    expect((await listing(page)).slice(-3)).toEqual(['# Bots', 'Zed', 'Juno'])
    await folderRow(page, 'Work').dragTo(folderRow(page, 'Clients'))
    expect((await listing(page)).filter((l) => l.startsWith('>'))).toEqual(['> Work', '> Clients', '> Later'])
    // Dropped on a section's label, a row goes to the end of the rows and a folder to the end of the folders.
    const bots = page.getByTestId('sidebar-list').locator('h2', { hasText: 'Bots' })
    await botRow(page, 'Zed').dragTo(bots)
    expect((await listing(page)).slice(-3)).toEqual(['# Bots', 'Juno', 'Zed'])
    // A row from a folder comes out and goes last; dropped on the folder it goes back in.
    await botRow(page, 'Atlas').dragTo(bots)
    expect((await listing(page)).slice(-4)).toEqual(['# Bots', 'Juno', 'Zed', 'Atlas'])
    await botRow(page, 'Atlas').dragTo(folderRow(page, 'Work'))
    expect((await listing(page)).slice(-3)).toEqual(['# Bots', 'Juno', 'Zed'])
    // While a search hides rows, a drop moves between folders but never reorders.
    await page.getByTestId('sidebar').getByPlaceholder('Search').fill('u')
    await expect(botRow(page, 'Zed')).toHaveCount(0)
    await botRow(page, 'Juno').dragTo(bots)
    await page.getByTestId('sidebar').getByPlaceholder('Search').fill('')
    expect((await listing(page)).slice(-3)).toEqual(['# Bots', 'Juno', 'Zed'])
    await folderRow(page, 'Work').dragTo(bots)
    expect((await listing(page)).filter((l) => l.startsWith('>'))).toEqual(['> Clients', '> Later', '> Work'])

    // ---- rename and delete a folder; what was in it stays ----
    await folderRow(page, 'Work').click({ button: 'right' })
    await menu(page, 'folder-rename').click()
    await expect(page.getByTestId('folder-name')).toHaveValue('Work')
    await page.getByTestId('folder-name').fill('Personal')
    await page.getByTestId('folder-submit').click()
    await expect(folderRow(page, 'Personal')).toBeVisible()
    await folderRow(page, 'Later').click({ button: 'right' })
    await menu(page, 'folder-delete').click()
    await expect(dialog).toContainText('It is empty.')
    await page.getByTestId('folder-submit').click()
    await expect(folderRow(page, 'Later')).toHaveCount(0)

    // Quit and start again: folders, what is in them and the sort are as they were left.
    const before = await listing(page)
    t = await t.restart()
    ;({ page, rpc } = t)
    await expect(botRow(page, 'Zed')).toBeVisible()
    expect(await listing(page)).toEqual(before)
    await folderRow(page, 'Personal').click({ button: 'right' })
    await menu(page, 'folder-delete').click()
    await expect(page.getByTestId('folder-dialog')).toContainText('stays in the list')
    await page.getByTestId('folder-submit').click()
    await expect(botRow(page, 'Atlas')).toBeVisible()
    expect((await listing(page)).filter((l) => l.startsWith('>'))).toEqual(['> Clients'])

    // ---- other right-click menus ----
    await botRow(page, 'Atlas').click({ button: 'right' })
    await expect(page.getByTestId('row-menu').locator('[data-menu]')).toHaveText(['Open chat', 'Settings', 'Move to folder', 'Copy name', 'Delete bot…'])
    await menu(page, 'open-settings').click()
    await expect(page.getByTestId('panel')).toHaveAttribute('data-kind', 'settings')
    await expect(page.getByTestId('chat-title')).toHaveText('Atlas')
    // "Delete bot…" opens that bot's Danger page; another bot opens on its overview.
    await botRow(page, 'Zed').click()
    await botRow(page, 'Atlas').click({ button: 'right' })
    await menu(page, 'remove').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Atlas')
    await expect(page.getByTestId('panel').getByTestId('bot-delete')).toBeVisible()
    await botRow(page, 'Juno').click()
    await expect(page.getByTestId('panel')).toHaveAttribute('data-kind', 'personal')
    await expect(page.getByTestId('panel').getByTestId('bot-delete')).toHaveCount(0)
    await botRow(page, 'Atlas').click()
    await say(page, 'copy me')
    const mine = page.locator('[data-role="user"]').last()
    await mine.click({ button: 'right' })
    await expect(menu(page, 'copy-message')).toBeVisible()
    await shot(page, 'menu-message.png')
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('row-menu')).toHaveCount(0)

    // ---- the same in the light theme ----
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="appearance"]').click()
    await page.locator('[data-theme-choice="light"]').click()
    await shot(page, 'app-settings-light.png')
    await page.getByTestId('settings-close').click()
    await botRow(page, 'Atlas').click({ button: 'right' })
    await menu(page, 'move-to-folder').hover()
    await expect(page.getByTestId('row-submenu')).toBeVisible()
    if (process.env.BOSUN_SHOTS) await page.waitForTimeout(1500)
    await shot(page, 'sidebar-menu-light.png')
    await page.keyboard.press('Escape')
    await page.keyboard.press('Escape')
  } finally {
    await t.close()
  }
})

test('app settings are a page with a grouped nav; models are searched in a list; fields show no blue ring', async () => {
  const t = await launch()
  try {
    const { page, rpc } = t
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await botRow(page, 'Atlas').click()

    // ---- the settings page ----
    await page.getByTestId('open-settings').click()
    const settings = page.getByTestId('settings')
    await expect(settings).toHaveAttribute('data-tab', 'general')
    await expect(settings.locator('[data-settings-tab]')).toHaveText(['General', 'Appearance', 'Skills', 'MCP servers', 'Tools', 'Agents', 'Vault', 'Hosts', 'Devices'])
    await expect(settings.getByTestId('settings-nav-group').locator('h3')).toHaveText(['App', 'Library', 'Models', 'Security', 'Machines'])
    const box = (await settings.boundingBox())!
    const view = page.viewportSize() ?? (await page.evaluate(() => ({ width: window.innerWidth, height: window.innerHeight })))
    expect([Math.round(box.width), Math.round(box.height)]).toEqual([view.width, view.height])
    await expect(settings.getByTestId('show-tools')).toBeVisible()
    await shot(page, 'app-settings.png')
    await page.locator('[data-settings-tab="appearance"]').click()
    await expect(settings.locator('[data-theme-choice="light"]')).toBeVisible()
    await expect(settings.getByTestId('show-tools')).toHaveCount(0)
    await page.locator('[data-settings-tab="hosts"]').click()
    await expect(settings.getByTestId('host-row').first()).toBeVisible()
    await shot(page, 'app-settings-hosts.png')
    await page.locator('[data-settings-tab="vault"]').click()
    await expect(settings.getByTestId('vault-add-key')).toBeVisible()
    await page.locator('[data-settings-tab="agents"]').click()
    await expect(settings.getByTestId('model-source-add-key')).toBeVisible()
    // Reached with the keyboard, a button and a checkbox still show where the focus is.
    await page.locator('[data-settings-tab="general"]').click()
    const shadowOf = (el: Locator): Promise<string> => el.evaluate((e) => getComputedStyle(e).boxShadow)
    // Back to the search field, then Back.
    await page.keyboard.press('Shift+Tab')
    await expect(page.getByTestId('settings-search')).toBeFocused()
    await page.keyboard.press('Shift+Tab')
    await expect(page.getByTestId('settings-close')).toBeFocused()
    expect(await shadowOf(page.getByTestId('settings-close'))).not.toBe('none')
    for (let i = 0; i < 12 && !(await settings.getByTestId('show-tools').evaluate((e) => e === document.activeElement)); i++) await page.keyboard.press('Tab')
    await expect(settings.getByTestId('show-tools')).toBeFocused()
    expect(await shadowOf(settings.getByTestId('show-tools'))).not.toBe('none')
    await page.locator('[data-settings-tab="agents"]').click()
    // Back closes it; it opens again on the tab it was left on. Esc closes it too.
    await page.getByTestId('settings-close').click()
    await expect(settings).toHaveCount(0)
    await page.keyboard.press('ControlOrMeta+,')
    await expect(settings).toHaveAttribute('data-tab', 'agents')
    await page.keyboard.press('Escape')
    await expect(settings).toHaveCount(0)

    // ---- the model list, when a bot is made ----
    await page.getByTestId('new-menu').click()
    await page.getByTestId('new-bot').click()
    await page.locator('[data-testid="create-bot-kind"] [data-kind="personal"]').click()
    await page.getByTestId('bot-name').fill('Nova')
    await page.getByTestId('create-bot-harness').selectOption('claude')
    const field = page.getByTestId('create-bot-model')
    await field.click()
    const list = page.getByTestId('model-list')
    await expect(list.locator('[data-model]').first()).toHaveText(/Default/)
    await expect(list.locator('[data-model="sonnet"]')).toContainText('Latest Sonnet')
    await shot(page, 'model-picker.png')
    // The list is what the agent says it runs. Typing searches; every word must match, in any order.
    await field.pressSequentially('deep fake')
    await expect(list.locator('[data-model="deep fake"]')).toContainText('Use this name')
    const found = await list.locator('[data-model]').evaluateAll((els) => els.map((e) => e.getAttribute('data-model') ?? ''))
    expect(found).toEqual(['fake-deep', 'deep fake'])
    await field.fill('haiku')
    await list.locator('[data-model="haiku"]').click()
    await expect(field).toHaveValue('haiku')
    await expect(list).toHaveCount(0)
    // Arrow keys and Enter pick; Esc closes the list and leaves the dialog open.
    await field.press('ArrowDown')
    await expect(list).toBeVisible()
    await field.press('Escape')
    await expect(list).toHaveCount(0)
    await expect(page.getByTestId('create-bot')).toBeVisible()
    // Enter keeps what was typed, even when it is the start of a name on the list...
    await field.fill('fake-de')
    await expect(list.locator('[data-model="fake-deep"]')).toBeVisible()
    await field.press('Enter')
    await expect(field).toHaveValue('fake-de')
    await expect(list).toHaveCount(0)
    // ...and takes a row once the arrows chose one: the first press lands on the first match.
    await field.fill('fake-')
    await expect(list.locator('[data-at]')).toHaveCount(0)
    const first = await list.locator('[data-model]').first().getAttribute('data-model')
    expect(first).toMatch(/^fake-/)
    await field.press('ArrowDown')
    await expect(list.locator('[data-at]')).toHaveAttribute('data-model', first!)
    await field.press('Enter')
    await expect(field).toHaveValue(first!)
    await field.fill('acme/own-model')
    await field.press('Enter')
    await expect(field).toHaveValue('acme/own-model')
    await page.getByTestId('create-bot-submit').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Nova')
    expect(rpc<{ name: string; model: string | null }[]>('bot.list').find((b) => b.name === 'Nova')?.model).toBe('acme/own-model')

    // The bot's own settings show exactly what it runs, in the message box's menu, and save what is picked.
    await page.getByTestId('open-bot-settings').click()
    await openSection(page, 'agent')
    const saved = page.getByTestId('bot-run')
    await expect(saved).toHaveAttribute('data-model', 'acme/own-model')
    await saved.click()
    await page.getByTestId('bot-run-menu').getByTestId('quick-model-input').fill('son')
    await page.getByTestId('bot-run-menu').locator('[data-model="sonnet"]').click()
    await expect.poll(() => rpc<{ name: string; model: string | null }[]>('bot.list').find((b) => b.name === 'Nova')?.model).toBe('sonnet')
    await page.keyboard.press('Escape')
    await openSection(page, 'approvals')

    // ---- every dropdown has the one chevron with room; a field in focus has no outline ----
    const select = page.locator('[data-testid="bot-settings-page"] select').first()
    await expect(select).toBeVisible()
    const look = await select.evaluate((el) => {
      const s = getComputedStyle(el)
      return { appearance: s.appearance, image: s.backgroundImage, right: parseFloat(s.paddingRight) }
    })
    expect(look.appearance).toBe('none')
    expect(look.image).toContain('svg')
    expect(look.right).toBeGreaterThanOrEqual(26)
    await select.focus()
    expect(await select.evaluate((el) => getComputedStyle(el).outlineStyle)).toBe('none')
  } finally {
    await t.close()
  }
})
