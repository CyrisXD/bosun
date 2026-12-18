import { type Locator, type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, say, shot, type Launched, openMode, reopen } from './helpers'

function makeRepo(): string {
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-layout-')))
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')
  return repo
}

/** The sidebar's list, top to bottom: folders (`> `), rows, and while searching the section labels (`# `). */
const listing = (page: Page): Promise<string[]> =>
  page
    .getByTestId('sidebar-list')
    .locator('[data-testid="search-section"], [data-testid="folder-row"], [data-testid="project-row"], [data-testid="bot-row"], [data-testid="group-row"]')
    .evaluateAll((els) =>
      els.map((e) =>
        e.matches('[data-testid="search-section"]')
          ? `# ${e.getAttribute('data-section')}`
          : e.matches('[data-testid="folder-row"]')
            ? `> ${e.getAttribute('data-folder')}`
            : (e.getAttribute('data-project') ?? e.getAttribute('data-bot') ?? e.getAttribute('data-group') ?? ''),
      ),
    )
/** The rail's tiles, top to bottom. */
const tiles = (page: Page): Promise<string[]> => page.getByTestId('section-tile').evaluateAll((els) => els.map((e) => e.getAttribute('data-section') ?? ''))
const tile = (page: Page, name: string): Locator => page.locator(`[data-testid="section-tile"][data-section="${name}"]`)
const botRow = (page: Page, name: string): Locator => page.locator(`[data-testid="bot-row"][data-bot="${name}"]`)
const folderRow = (page: Page, name: string): Locator => page.locator(`[data-testid="folder-row"][data-folder="${name}"]`)
const menu = (page: Page, id: string): Locator => page.locator(`[data-menu="${id}"]`)

test('the chat stays in the middle; the right panel has modes; both side columns resize', async () => {
  const repo = makeRepo()
  const t: Launched = await launch()
  try {
    const { page, rpc } = t
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    const panel = page.getByTestId('panel')
    const chat = page.getByTestId('chat')

    // A project: its modes are icons in the panel's top row, Overview first and open, and the chat is
    // there beside every one of them.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    const modes = page.getByTestId('mode-bar').locator('button[data-testid^="mode-"]')
    expect(await modes.evaluateAll((els) => els.map((e) => e.getAttribute('data-testid')))).toEqual(['mode-overview', 'mode-browser', 'mode-files', 'mode-source', 'mode-terminal', 'mode-device'])
    await expect(page.getByTestId('mode-overview')).toHaveAttribute('aria-pressed', 'true')
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    for (const mode of ['browser', 'files', 'source', 'terminal', 'overview'] as const) {
      await openMode(page, mode)
      await expect(page.getByTestId(`mode-${mode}`)).toHaveAttribute('aria-pressed', 'true')
      await expect(chat).toBeVisible()
      await expect(page.getByTestId('composer')).toBeVisible()
      await expect(page.getByTestId('chat-title')).toHaveText('Harbor')
    }
    // The chat works while a mode is open beside it.
    await openMode(page, 'source')
    await say(page, 'hello there')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toBeVisible()
    await expect(panel.getByTestId('source-control')).toBeVisible()
    await shot(page, 'layout-source-mode.png')
    await openMode(page, 'overview')
    await expect(panel.getByTestId('project-overview')).toBeVisible()
    await shot(page, 'layout-overview-mode.png')

    // The chat header's toggle hides the panel and brings it back on the mode it was left in.
    await page.getByTestId('panel-toggle').click()
    await expect(panel).toHaveCount(0)
    await expect(chat).toBeVisible()
    await page.getByTestId('panel-toggle').click()
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await page.getByTestId('mode-source').click()
    await expect(panel).toHaveAttribute('data-mode', 'source')

    // A bot that is not a project has Overview, Browser and Terminal; its settings are folds of the
    // Overview. Each chat opens on the mode it was left in.
    await botRow(page, 'Atlas').click()
    expect(await modes.evaluateAll((els) => els.map((e) => e.getAttribute('data-testid')))).toEqual(['mode-overview', 'mode-browser', 'mode-terminal', 'mode-device'])
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await shot(page, 'layout-bot-overview.png')
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(panel).toHaveAttribute('data-mode', 'source')
    await openSection(page, 'project')
    await expect(panel.getByTestId('project-settings')).toBeVisible()
    await shot(page, 'layout-settings-fold.png')

    // ⌘. hides the panel and leaves the chat alone; a mode asked for from a menu opens it again.
    await page.keyboard.press('Meta+Period')
    await expect(panel).toHaveCount(0)
    await expect(chat).toBeVisible()
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click({ button: 'right' })
    await menu(page, 'open-source').click()
    await expect(panel).toHaveAttribute('data-mode', 'source')
    // ⌘1 is the first icon.
    await page.keyboard.press('Meta+1')
    await expect(panel).toHaveAttribute('data-mode', 'overview')

    // One width for every mode, so the chat never moves when the mode changes.
    const width = async (el: Locator): Promise<number> => Math.round((await el.boundingBox())?.width ?? 0)
    const chatWidth = await width(chat)
    expect(await width(panel)).toBe(420)
    const pull = async (dx: number): Promise<void> => {
      const box = (await page.getByTestId('panel-resize').boundingBox())!
      const y = box.y + box.height / 2
      await page.mouse.move(box.x + box.width / 2, y)
      await page.mouse.down()
      await page.mouse.move(box.x + box.width / 2 + dx, y, { steps: 4 })
      await page.mouse.up()
    }
    await openMode(page, 'source')
    await pull(-140)
    expect(await width(panel)).toBe(560)
    expect(await width(chat)).toBe(chatWidth - 140)
    await openMode(page, 'overview')
    expect(await width(panel)).toBe(560)
    expect(await width(chat)).toBe(chatWidth - 140)
    await botRow(page, 'Atlas').click()
    await openMode(page, 'overview')
    expect(await width(panel)).toBe(560)
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()

    // The whole window: the panel takes it and the chat becomes a thin strip; the strip brings it back.
    await page.getByTestId('panel-expand').click()
    await expect(panel).toHaveAttribute('data-expanded', 'true')
    await expect(page.getByTestId('chat-strip')).toBeVisible()
    await expect(chat).toBeHidden()
    await page.keyboard.press('Meta+Shift+Period')
    await expect(panel).toHaveAttribute('data-expanded', 'false')
    await expect(chat).toBeVisible()

    // At its narrowest every mode still fits: nothing runs off the side.
    const spill = (): Promise<string[]> =>
      panel.evaluate((el) => {
        const box = el.getBoundingClientRect()
        return [...el.querySelectorAll('*')]
          .filter((e) => {
            if (!e.getClientRects().length || e.closest('pre, .cm-editor')) return false
            const r = e.getBoundingClientRect()
            return r.width > 0 && (r.right > box.right + 0.5 || r.left < box.left - 3.5)
          })
          .slice(0, 5)
          .map((e) => `${e.tagName.toLowerCase()}[${e.getAttribute('data-testid') ?? ''}] ${(e.textContent ?? '').trim().slice(0, 40)}`)
      })
    for (const mode of ['browser', 'files', 'source', 'terminal', 'overview'] as const) {
      await openMode(page, mode)
      await pull(600)
      expect(await width(panel)).toBe(300)
      expect(await spill(), mode).toEqual([])
      await shot(page, `panel-narrow-${mode}.png`)
    }
    // Every fold of the Overview fits too.
    const folds = await panel.locator('[data-testid="panel-section"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-section') ?? ''))
    expect(folds.length).toBeGreaterThan(10)
    for (const id of folds) {
      await openSection(page, id)
      expect(await spill(), `fold: ${id}`).toEqual([])
    }
    await pull(-160)

    // The left column's list drags like the right one: 220 to 440 px (beside the 76 px rail).
    const side = { boundingBox: async () => {
      const b = (await page.getByTestId('sidebar').boundingBox())!
      return { ...b, width: b.width - 76 }
    } } as unknown as Locator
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

    // Loaded again: the widths are as they were left.
    expect(await width(panel)).toBe(460)
    await reopen(page)
    expect(await width(side)).toBe(300)
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    expect(await width(page.getByTestId('panel'))).toBe(460)
    // One width for every mode.
    await openMode(page, 'source')
    expect(await width(page.getByTestId('panel'))).toBe(460)
  } finally {
    await t.close()
  }
})

test('sections in a rail, folders, sorts and right-click menus in the sidebar; a row that needs the owner says so', async () => {
  const repo = makeRepo()
  const t: Launched = await launch({ BOSUN_E2E_SECTIONS: 'default' })
  try {
    const { page, rpc } = t
    // Made in this order, so "Recent" lists the newest first: Zed, Juno, Atlas.
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const juno = rpc<{ id: string }>('bot.create', { name: 'Juno', colour: '#ff7ab6', kind: 'personal' })
    rpc('bot.create', { name: 'Zed', colour: '#2fd9c4', kind: 'personal' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    rpc('group.create', { name: 'Crew', bot_ids: [atlas.id, juno.id] })
    await expect(tile(page, 'Groups')).toBeVisible()
    const dialog = page.getByTestId('side-dialog')
    const nameField = page.getByTestId('side-name')
    const submit = page.getByTestId('side-submit')
    const list = page.getByTestId('sidebar-list')
    const search = page.getByTestId('side-search')

    // ---- to start, a tile a kind (one with nothing in it is left out); the list shows one section ----
    await page.getByTestId('sort-menu').click()
    await page.locator('[data-sort="name"]').click()
    expect(await tiles(page)).toEqual(['Projects', 'Agents', 'Groups'])
    await expect(tile(page, 'Agents').getByTestId('tile-count')).toHaveText('3')
    await expect(tile(page, 'Projects')).toHaveAttribute('aria-selected', 'true')
    expect(await listing(page)).toEqual(['Harbor'])
    await tile(page, 'Agents').click()
    await expect(list).toHaveAttribute('data-section', 'Agents')
    await expect(page.getByTestId('section-head')).toContainText('Agents')
    expect(await listing(page)).toEqual(['Atlas', 'Juno', 'Zed'])

    // ---- a section: from the rail's +; the name is needed and must be new; an icon is guessed, then picked ----
    await page.getByTestId('rail-new').click()
    await submit.click()
    await expect(page.getByTestId('side-error')).toHaveText('Give the section a name.')
    await nameField.fill('agents')
    await submit.click()
    await expect(page.getByTestId('side-error')).toHaveText('There is already a section with that name.')
    await nameField.fill('Personal')
    await expect(page.locator('[data-testid="side-icons"] [data-icon="house"]')).toHaveAttribute('aria-pressed', 'true')
    await page.locator('[data-testid="side-icons"] [data-icon="heart"]').click()
    await expect(page.locator('[data-testid="side-icons"] [data-icon="heart"]')).toHaveAttribute('aria-pressed', 'true')
    await nameField.press('Enter')
    await expect(dialog).toHaveCount(0)
    // Once the owner arranges the list, every section gets a tile, empty ones too; the new one is on screen.
    expect(await tiles(page)).toEqual(['Projects', 'Agents', 'Automations', 'Groups', 'Personal'])
    await expect(tile(page, 'Personal')).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByTestId('section-empty')).toContainText('Nothing in Personal yet.')

    // ---- moving rows: the "Move to" menu, and a drag onto a tile ----
    await tile(page, 'Agents').click()
    await botRow(page, 'Atlas').click({ button: 'right' })
    await menu(page, 'move-to').hover()
    await expect(page.getByTestId('row-submenu').locator('[data-menu]')).toHaveText(['Projects', 'Agents', 'Automations', 'Groups', 'Personal', 'New folder…', 'New section…'])
    await menu(page, 'move-section-Personal').click()
    await expect(botRow(page, 'Atlas')).toHaveCount(0)
    await botRow(page, 'Juno').dragTo(tile(page, 'Personal'))
    await expect(botRow(page, 'Juno')).toHaveCount(0)
    await tile(page, 'Groups').click()
    await page.locator('[data-testid="group-row"][data-group="Crew"]').dragTo(tile(page, 'Personal'))
    await expect(page.getByTestId('section-empty')).toBeVisible()
    await expect(tile(page, 'Personal').getByTestId('tile-count')).toHaveText('3')
    await tile(page, 'Personal').click()
    expect(await listing(page)).toEqual(['Atlas', 'Crew', 'Juno'])

    // ---- folders: made from a row (which goes in), names new within their section ----
    await tile(page, 'Agents').click()
    await botRow(page, 'Zed').click({ button: 'right' })
    await menu(page, 'move-to').hover()
    await menu(page, 'move-new-folder').click()
    await nameField.fill('Home')
    await submit.click()
    expect(await listing(page)).toEqual(['> Home', 'Zed'])
    await page.getByTestId('new-menu').click()
    await page.getByTestId('new-folder').click()
    await nameField.fill('home')
    await submit.click()
    await expect(page.getByTestId('side-error')).toHaveText('There is already a folder with that name in this section.')
    await page.keyboard.press('Escape')
    // A folder dragged onto a tile takes what is in it along.
    await folderRow(page, 'Home').dragTo(tile(page, 'Personal'))
    await expect(folderRow(page, 'Home')).toHaveCount(0)
    await tile(page, 'Personal').click()
    expect(await listing(page)).toEqual(['> Home', 'Zed', 'Atlas', 'Crew', 'Juno'])
    await shot(page, 'sidebar-sections.png')

    // ---- tiles move: by drag, by Alt+↑/↓, by their menu; the arrows walk them ----
    await tile(page, 'Personal').dragTo(tile(page, 'Projects'))
    expect(await tiles(page)).toEqual(['Personal', 'Projects', 'Agents', 'Automations', 'Groups'])
    await tile(page, 'Personal').focus()
    await page.keyboard.press('Alt+ArrowDown')
    expect(await tiles(page)).toEqual(['Projects', 'Personal', 'Agents', 'Automations', 'Groups'])
    await expect(tile(page, 'Personal')).toBeFocused()
    await tile(page, 'Groups').click({ button: 'right' })
    await menu(page, 'move-up').click()
    expect(await tiles(page)).toEqual(['Projects', 'Personal', 'Agents', 'Groups', 'Automations'])
    // Dropped on the lower half of a tile, a tile goes after it, so one can go last.
    await tile(page, 'Groups').dragTo(tile(page, 'Automations'), { targetPosition: { x: 20, y: 46 } })
    expect(await tiles(page)).toEqual(['Projects', 'Personal', 'Agents', 'Automations', 'Groups'])
    await tile(page, 'Personal').focus()
    await page.keyboard.press('ArrowUp')
    await expect(tile(page, 'Projects')).toBeFocused()
    await expect(tile(page, 'Projects')).toHaveAttribute('aria-selected', 'true')
    await page.keyboard.press('ArrowDown')
    await expect(tile(page, 'Personal')).toHaveAttribute('aria-selected', 'true')

    // ---- needs you: the row, its face, its folder when folded, and its tile from any section ----
    const atlasRow = page.locator('[data-testid="side-row"]').filter({ has: botRow(page, 'Atlas') })
    await expect(atlasRow).toHaveAttribute('data-needs', 'false')
    rpc('item.add', { bot_id: atlas.id, title: 'Renew the domain', status: 'needs_you' })
    await expect(atlasRow).toHaveAttribute('data-needs', 'true')
    await expect(atlasRow.locator('svg[data-state]')).toHaveAttribute('data-state', 'confused')
    await expect(atlasRow.getByTestId('row-line')).toHaveText('Renew the domain')
    await expect(atlasRow.getByTestId('needs-badge')).toHaveText('1')
    await expect(tile(page, 'Personal').getByTestId('tile-needs')).toHaveText('1')
    await tile(page, 'Agents').click()
    await expect(tile(page, 'Personal')).toHaveAttribute('data-needs', 'true')
    if (process.env.BOSUN_SHOTS) await page.waitForTimeout(1500)
    await shot(page, 'sidebar-needs-you.png')
    // A search looks in every section and says which each match is in.
    await search.fill('at')
    expect(await listing(page)).toEqual(['# Personal', 'Atlas'])
    await search.fill('r')
    expect(await listing(page)).toEqual(['# Projects', 'Harbor', '# Personal', 'Crew'])
    await search.fill('')
    await expect(list).toHaveAttribute('data-section', 'Agents')
    // A chat opened from somewhere else brings its section on screen.
    await page.keyboard.press('ControlOrMeta+k')
    await page.getByTestId('palette').getByPlaceholder('Jump to an agent or run a command').fill('Juno')
    await page.keyboard.press('Enter')
    await expect(page.getByTestId('chat-title')).toHaveText('Juno')
    await expect(tile(page, 'Personal')).toHaveAttribute('aria-selected', 'true')

    // ---- Manual: rows and folders go where they are dropped, or with Alt+↑/↓ ----
    await page.getByTestId('sort-menu').click()
    await page.locator('[data-sort="manual"]').click()
    await botRow(page, 'Juno').dragTo(botRow(page, 'Atlas'))
    expect(await listing(page)).toEqual(['> Home', 'Zed', 'Juno', 'Atlas', 'Crew'])
    await botRow(page, 'Juno').focus()
    await page.keyboard.press('Alt+ArrowDown')
    expect(await listing(page)).toEqual(['> Home', 'Zed', 'Atlas', 'Juno', 'Crew'])
    // A folder can sit among the rows.
    await folderRow(page, 'Home').dragTo(page.locator('[data-testid="group-row"][data-group="Crew"]'))
    expect(await listing(page)).toEqual(['Atlas', 'Juno', '> Home', 'Zed', 'Crew'])
    // While a search hides rows, a drop moves between places but never reorders.
    await search.fill('e')
    await expect(botRow(page, 'Atlas')).toHaveCount(0)
    await page.locator('[data-testid="group-row"][data-group="Crew"]').dragTo(folderRow(page, 'Home'))
    await search.fill('')
    expect(await listing(page)).toEqual(['Atlas', 'Juno', '> Home', 'Zed', 'Crew'])
    await expect(folderRow(page, 'Home')).toContainText('2')
    await page.getByTestId('sort-menu').click()
    await page.locator('[data-sort="name"]').click()

    // ---- the rail hides and shows (a button, ⌘⇧S); hidden, the section's name picks another ----
    await page.getByTestId('rail-toggle').click()
    await expect(page.getByTestId('section-rail')).toHaveCount(0)
    await page.getByTestId('section-switch').click()
    await page.locator('[data-testid="switch-section"][data-section="Agents"]').click()
    await expect(list).toHaveAttribute('data-section', 'Agents')
    await page.keyboard.press('ControlOrMeta+Shift+s')
    await expect(page.getByTestId('section-rail')).toBeVisible()
    await tile(page, 'Personal').click()

    // ---- edit and delete; nothing in them is lost ----
    await tile(page, 'Personal').click({ button: 'right' })
    await menu(page, 'section-edit').click()
    await expect(nameField).toHaveValue('Personal')
    await expect(page.locator('[data-testid="side-icons"] [data-icon="heart"]')).toHaveAttribute('aria-pressed', 'true')
    await nameField.fill('Home life')
    await page.locator('[data-testid="side-icons"] [data-icon="star"]').click()
    await submit.click()
    await expect(tile(page, 'Home life')).toBeVisible()
    await expect(page.getByTestId('section-head')).toContainText('Home life')
    await tile(page, 'Automations').click({ button: 'right' })
    await menu(page, 'section-delete').click()
    await expect(dialog).toContainText('It is empty. New automations will land in “Agents”.')
    await submit.click()
    await expect(tile(page, 'Automations')).toHaveCount(0)

    // Loaded again with the rail hidden: sections, folders, what is in them, the sort, the
    // section on screen and the hidden rail are as they were left.
    await page.getByTestId('rail-toggle').click()
    const before = await listing(page)
    await reopen(page)
    await expect(botRow(page, 'Atlas')).toBeVisible()
    await expect(page.getByTestId('section-rail')).toHaveCount(0)
    expect(await listing(page)).toEqual(before)
    await page.getByTestId('rail-toggle').click()
    expect(await tiles(page)).toEqual(['Projects', 'Home life', 'Agents', 'Groups'])
    // The host keeps them, so every app and phone reads the same.
    const kept = rpc<{ sections: { name: string; icon: string }[] }>('side.get', {})
    expect(kept.sections.map((x) => `${x.name}:${x.icon}`)).toEqual(['Projects:folder', 'Home life:star', 'Agents:bot', 'Groups:users'])

    const dialog2 = page.getByTestId('side-dialog')
    await tile(page, 'Home life').click({ button: 'right' })
    await menu(page, 'section-delete').click()
    await expect(dialog2).toContainText('Its 1 folder, 3 agents and 1 group move to:')
    await page.getByTestId('side-into').selectOption({ label: 'Agents' })
    await page.getByTestId('side-submit').click()
    // The section on screen gives way to where its contents went.
    await expect(tile(page, 'Agents')).toHaveAttribute('aria-selected', 'true')
    expect(await listing(page)).toEqual(['> Home', 'Crew', 'Zed', 'Atlas', 'Juno'])
    await folderRow(page, 'Home').click({ button: 'right' })
    await menu(page, 'folder-delete').click()
    await expect(dialog2).toContainText('stays in its section')
    await page.getByTestId('side-submit').click()
    expect(await listing(page)).toEqual(['Atlas', 'Crew', 'Juno', 'Zed'])

    // ---- a bot made from a section's + lands in that section ----
    await tile(page, 'Projects').click()
    await page.getByTestId('new-menu').click()
    await page.getByTestId('new-bot').click()
    await page.locator('[data-testid="create-bot-kind"] [data-kind="personal"]').click()
    await page.getByTestId('bot-name').fill('Nova')
    await page.getByTestId('create-bot-submit').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Nova')
    await expect(tile(page, 'Projects')).toHaveAttribute('aria-selected', 'true')
    expect(await listing(page)).toEqual(['Harbor', 'Nova'])

    // ---- other right-click menus ----
    await tile(page, 'Agents').click()
    await botRow(page, 'Atlas').click({ button: 'right' })
    await expect(page.getByTestId('row-menu').locator('[data-menu]')).toHaveText(['Open chat', 'Settings', 'Mark as unread', 'Move to', 'Copy name', 'Delete agent…'])
    await menu(page, 'open-settings').click()
    await expect(page.getByTestId('panel')).toHaveAttribute('data-mode', 'overview')
    await expect(page.locator('[data-testid="panel-section"][data-section="agent"]')).toHaveAttribute('data-collapsed', 'false')
    await expect(page.getByTestId('chat-title')).toHaveText('Atlas')
    // "Delete bot…" opens that agent's Danger fold; another bot opens on its Overview.
    await botRow(page, 'Zed').click()
    await botRow(page, 'Atlas').click({ button: 'right' })
    await menu(page, 'remove').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Atlas')
    await expect(page.getByTestId('panel').getByTestId('bot-delete')).toBeVisible()
    await botRow(page, 'Juno').click()
    await expect(page.getByTestId('panel')).toHaveAttribute('data-mode', 'overview')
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
    await shot(page, 'sidebar-sections-light.png')
    await botRow(page, 'Atlas').click({ button: 'right' })
    await menu(page, 'move-to').hover()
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
    await expect(settings.locator('[data-settings-tab]')).toHaveText(['General', 'Appearance', 'Skills', 'MCP servers', 'Tools', 'Harnesses', 'Local engines', 'Vault', 'Hosts', 'Devices'])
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
    await page.locator('[data-settings-tab="harnesses"]').click()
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
    for (let i = 0; i < 16 && !(await settings.getByTestId('show-tools').evaluate((e) => e === document.activeElement)); i++) await page.keyboard.press('Tab')
    await expect(settings.getByTestId('show-tools')).toBeFocused()
    expect(await shadowOf(settings.getByTestId('show-tools'))).not.toBe('none')
    await page.locator('[data-settings-tab="harnesses"]').click()
    // Back closes it; it opens again on the tab it was left on. Esc closes it too.
    await page.getByTestId('settings-close').click()
    await expect(settings).toHaveCount(0)
    await page.keyboard.press('ControlOrMeta+,')
    await expect(settings).toHaveAttribute('data-tab', 'harnesses')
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
    // A long name is shown whole, wrapped rather than cut off.
    const long = 'openrouter/deepseek/deepseek-chat-v3.1-terminus-extended'
    await field.fill(long)
    const name = list.locator(`[data-model="${long}"] [data-testid="model-name"]`)
    await expect(name).toHaveText(long)
    expect(await name.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true)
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

    // The agent's own settings show exactly what it runs, in the message box's menu, and save what is picked.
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
    const select = page.getByTestId('panel').locator('select').first()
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
