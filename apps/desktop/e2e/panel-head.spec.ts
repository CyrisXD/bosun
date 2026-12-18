import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { hostname, tmpdir, userInfo } from 'node:os'
import { join } from 'node:path'
import { type Launched, launch, openMode, panelTo, say, screenOf, themedShot, settle } from './helpers'

/** The panel's own top row: its mode icons; the header above the Overview; the owner's shells. */
test('the panel holds its modes, opens on the agent, and has shells in the project folder', async () => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-head-'))
  const repo = join(tmp, 'harbor')
  mkdirSync(repo)
  const git = (...args: string[]) => execFileSync('git', ['-C', repo, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  writeFileSync(join(repo, 'notes.md'), 'first\n')
  writeFileSync(join(repo, '.gitignore'), '.bosun/\n')
  git('add', '-A')
  git('commit', '-q', '-m', 'first')

  // A plain shell, never the machine's own login shell and its startup files.
  const t: Launched = await launch({ BOSUN_SHELL: '/bin/sh' })
  try {
    const { page, rpc } = t
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('item.add', { bot_id: atlas.id, title: 'Renew the domain', status: 'in_progress' })
    rpc('bot.create', { name: 'Nightwatch', colour: '#2fd9c4', kind: 'automation' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    const panel = page.getByTestId('panel')
    const chat = page.getByTestId('chat')
    await page.getByTestId('rail-toggle').click()

    // ---- the chat header keeps find, its menu and the panel's toggle; the modes are in the panel ----
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await expect(chat.getByTestId('mode-bar')).toHaveCount(0)
    await expect(chat.getByTestId('panel-toggle')).toHaveAttribute('aria-pressed', 'true')
    const modes = panel.getByTestId('mode-bar').locator('button')
    expect(await modes.evaluateAll((els) => els.map((e) => e.getAttribute('data-testid')))).toEqual(['mode-overview', 'mode-browser', 'mode-files', 'mode-source', 'mode-terminal', 'mode-device'])
    await expect(panel.getByTestId('mode-overview')).toHaveAttribute('aria-pressed', 'true')
    // The open mode's icon again changes nothing; the toggle hides the panel and brings it back
    // on the mode it was left in.
    await openMode(page, 'source')
    await panel.getByTestId('mode-source').click()
    await expect(panel).toHaveAttribute('data-mode', 'source')
    await chat.getByTestId('panel-toggle').click()
    await expect(panel).toHaveCount(0)
    await expect(chat.getByTestId('panel-toggle')).toHaveAttribute('aria-pressed', 'false')
    await chat.getByTestId('panel-toggle').click()
    await expect(panel).toHaveAttribute('data-mode', 'source')
    // ⌘1 to ⌘5 still pick the modes, ⌘. still hides the panel.
    await page.keyboard.press('ControlOrMeta+1')
    await expect(panel).toHaveAttribute('data-mode', 'overview')
    await page.keyboard.press('ControlOrMeta+3')
    await expect(panel).toHaveAttribute('data-mode', 'files')
    await page.keyboard.press('ControlOrMeta+1')

    // A bot opens a page while the owner is in Source control: a dot on Browser. Hidden, the
    // panel's toggle carries the dot for it.
    await openMode(page, 'source')
    await say(page, '[[show:browser_open {"url":"README.md"}]]')
    await expect(panel.getByTestId('mode-browser')).toHaveAttribute('data-dot', 'true')
    await expect(chat.getByTestId('panel-toggle-dot')).toHaveCount(0)
    await page.keyboard.press('ControlOrMeta+.')
    await expect(panel).toHaveCount(0)
    await expect(chat.getByTestId('panel-toggle-dot')).toBeVisible()
    await expect(chat.getByTestId('panel-toggle')).toHaveAttribute('data-dot', 'true')
    await chat.getByTestId('panel-toggle').click()
    await expect(panel).toHaveAttribute('data-mode', 'source')
    await expect(chat.getByTestId('panel-toggle-dot')).toHaveCount(0)
    await openMode(page, 'browser')
    await expect(panel.getByTestId('mode-browser')).not.toHaveAttribute('data-dot', 'true')
    await openMode(page, 'overview')

    // Expanded, the panel still shows its modes.
    await page.getByTestId('panel-expand').click()
    await expect(panel.getByTestId('mode-bar').locator('button')).toHaveCount(6)
    await page.getByTestId('panel-expand').click()

    // ---- the header: the bot, how it stands and how its work goes ----
    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    const hero = panel.getByTestId('panel-hero')
    await expect(hero.getByTestId('hero-name')).toHaveText('Atlas')
    await expect(hero.getByTestId('panel-status')).toHaveText('Idle')
    await expect(hero.getByTestId('hero-model')).toContainText('Fake')
    await expect(hero.getByTestId('hero-speed')).toHaveText('—')
    await expect(hero.getByTestId('hero-today')).toHaveText('$0.00')
    // A reply this app watched gives the speed.
    await say(page, 'Looking now. [[sleep:900]] All good with the domain.')
    await expect(page.locator('[data-role="bot"][data-status="done"]').last()).toBeVisible()
    // No profile fold repeats it.
    await expect(panel.locator('[data-testid="panel-section"][data-section="profile"]')).toHaveCount(0)
    await settle(page, 300)
    await themedShot(page, 'panel-hero-420')
    await panelTo(page, 300)
    await themedShot(page, 'panel-hero-300')
    await panelTo(page, 600)
    await themedShot(page, 'panel-hero-600')
    await panelTo(page, 420)

    // A pencil on the face edits the name and the colour in place; Esc puts the name back.
    await hero.getByTestId('hero-edit').hover()
    await settle(page, 200)
    await themedShot(page, 'panel-hero-hover')
    await hero.getByTestId('hero-edit').click()
    const name = hero.getByTestId('bot-settings-name')
    await expect(name).toBeFocused()
    await name.fill('Nobody')
    await name.press('Escape')
    await expect(hero.getByTestId('hero-name')).toHaveText('Atlas')
    await hero.getByTestId('hero-edit').click()
    await name.fill('Atlas Prime')
    await hero.getByTestId('hero-edit-panel').locator('[data-colour="Pink"]').click()
    await themedShot(page, 'panel-hero-edit')
    await hero.getByTestId('hero-edit-done').click()
    await expect(hero.getByTestId('hero-name')).toHaveText('Atlas Prime')
    await expect(chat.getByTestId('chat-title')).toHaveText('Atlas Prime')
    await expect.poll(() => rpc<{ id: string; name: string; colour: string }[]>('bot.list').find((b) => b.id === atlas.id)?.colour).not.toBe('#44e3ff')

    // An automation says when it runs next; a group shows its members' faces.
    await page.locator('[data-testid="bot-row"][data-bot="Nightwatch"]').click()
    await expect(hero.getByTestId('panel-status')).toContainText('Idle')
    await themedShot(page, 'panel-hero-automation')
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await openMode(page, 'overview')
    await themedShot(page, 'panel-hero-project')

    // ---- the owner's shell, in the project's folder ----
    await openMode(page, 'terminal')
    await expect(panel.getByTestId('terminal-empty')).toBeVisible()
    await themedShot(page, 'panel-terminal-empty')
    await panel.getByTestId('shell-open').click()
    await expect(panel.getByTestId('shell-tab')).toHaveText(['Shell'])
    const terminal = panel.getByTestId('terminal')
    await expect(terminal).toHaveAttribute('data-state', 'live')
    await terminal.click()
    await page.keyboard.type('echo hi\n')
    await expect.poll(() => screenOf(page)).toContain('hi\n')
    // It started in the project's folder (said without the path, which wraps on a narrow screen).
    await page.keyboard.type(`[ "$PWD" = "${realpathSync(repo)}" ] && echo in-the-project\n`)
    await expect.poll(() => screenOf(page)).toMatch(/^in-the-project$/m)
    // + opens a second; ⌘` from anywhere a third, and they are tabs.
    await panel.getByTestId('shell-new').click()
    await expect(panel.getByTestId('shell-tab')).toHaveText(['Shell', 'Shell 2'])
    await openMode(page, 'overview')
    await page.getByTestId('composer').click()
    await page.keyboard.press('ControlOrMeta+Backquote')
    await expect(panel).toHaveAttribute('data-mode', 'terminal')
    await expect(panel.getByTestId('shell-tab')).toHaveText(['Shell', 'Shell 2', 'Shell 3'])
    await expect(panel.getByTestId('shell-tab').nth(2)).toHaveAttribute('aria-selected', 'true')
    await themedShot(page, 'panel-terminal-shells')
    await panelTo(page, 300)
    await expect.poll(async () => Math.round((await panel.boundingBox())?.width ?? 0)).toBe(300)
    // The test shell's prompt is a plain "$ ": no host or user name of the machine in a picture.
    await expect.poll(() => screenOf(page)).toMatch(/^\$/)
    const screen = await screenOf(page)
    expect(screen).not.toContain(hostname().split('.')[0]!)
    expect(screen).not.toContain(userInfo().username)
    await themedShot(page, 'panel-terminal-shells-300')
    await panelTo(page, 420)
    // The app menu's Terminal › New Shell (⌘` as a menu accelerator, which macOS leaves to the app).
    // ⌘` reaches the page as a key and the menu as an accelerator: a second within 400 ms is the
    // same press and is dropped, so this one comes after that.
    await page.waitForTimeout(450)
    await t.app.evaluate(({ BrowserWindow, Menu }) => {
      const item = Menu.getApplicationMenu()?.getMenuItemById('new-shell')
      if (item?.accelerator !== 'CmdOrCtrl+`') throw new Error('no New Shell item with ⌘`')
      const labels = Menu.getApplicationMenu()!.items.map((i) => i.label)
      const window = labels.indexOf('Window')
      if (window >= 0 && labels.indexOf('Terminal') > window) throw new Error(`Terminal after Window: ${labels.join(', ')}`)
      item.click(undefined, BrowserWindow.getAllWindows()[0])
    })
    await expect(panel.getByTestId('shell-tab')).toHaveCount(4)
    // The chat's menu has no terminal item; Clear chat has its icon.
    await chat.getByTestId('chat-menu').click()
    await expect(page.locator('[data-menu="open-terminal"]')).toHaveCount(0)
    await expect(page.locator('[data-menu="clear-chat"] svg')).toHaveCount(1)
    await page.keyboard.press('Escape')

    // ---- a middle click closes a tab ----
    await panel.getByTestId('shell-tab').nth(3).click({ button: 'middle' })
    await panel.getByTestId('shell-tab').nth(2).click({ button: 'middle' })
    await panel.getByTestId('shell-tab').nth(1).click({ button: 'middle' })
    await expect(panel.getByTestId('shell-tab')).toHaveText(['Shell'])
    await expect.poll(() => rpc<unknown[]>('shell.list', { bot_id: rpc<{ id: string; project_id: string | null }[]>('bot.list').find((b) => b.project_id)!.id }).length).toBe(1)
    // `exit` in the shell closes it too.
    await terminal.click()
    await page.keyboard.type('exit\n')
    await expect(panel.getByTestId('shell-tab')).toHaveCount(0)

    // Files: a middle click closes a tab; one with edits asks first.
    await openMode(page, 'files')
    await panel.locator('[data-testid="file-row"][data-path="README.md"], [data-path="README.md"]').first().click()
    await panel.locator('[data-path="notes.md"]').first().click()
    const tabs = panel.getByTestId('file-tab')
    await expect(tabs).toHaveCount(2)
    await tabs.first().click({ button: 'middle' })
    await expect(tabs).toHaveCount(1)
    await page.locator('.cm-content').click()
    await page.keyboard.type('more ')
    await expect(tabs.first()).toHaveAttribute('data-dirty', 'true')
    let asked = ''
    page.once('dialog', (d) => {
      asked = d.message()
      void d.dismiss()
    })
    await tabs.first().click({ button: 'middle' })
    expect(asked).toContain('not saved')
    await expect(tabs).toHaveCount(1)
    page.once('dialog', (d) => void d.accept())
    await tabs.first().click({ button: 'middle' })
    await expect(tabs).toHaveCount(0)
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
