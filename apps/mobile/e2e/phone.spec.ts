import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { blocksFit, daemon, say, shot } from './helpers'

// A 1×1 PNG, as a "photo".
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64')

test('the phone pairs, shows what needs the owner, chats, answers cards, follows a worker and shows usage', async ({ page }) => {
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-phone-repo-'))
  const repo = join(tmp, 'harbor')
  mkdirSync(repo)
  const git = (...args: string[]) =>
    execFileSync('git', ['-C', repo, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  writeFileSync(join(repo, '.gitignore'), '.bosun/\n')
  git('add', '-A')
  git('commit', '-q', '-m', 'first')

  const host = await daemon('Studio')
  const { rpc } = host
  try {
    const ada = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    const juno = rpc<{ id: string }>('bot.create', { name: 'Juno', colour: '#ff7ab6', kind: 'personal' })
    const night = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Nightwatch', colour: '#2fd9c4', kind: 'automation' })
    const harbor = rpc<{ bot: { id: string; chat_id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    rpc('group.create', { name: 'Launch', bot_ids: [ada.id, juno.id] })
    rpc('item.add', { bot_id: ada.id, title: 'Renew the domain', status: 'needs_you' })

    // ---- pairing: a wrong link says why; the real one gives this phone its own access ----
    await page.goto('/')
    await expect(page.getByTestId('pair')).toBeVisible()
    await expect(page.getByTestId('pair-add')).toBeDisabled()
    await page.getByTestId('pair-link').fill('https://example.com/not-a-link')
    await page.getByTestId('pair-add').tap()
    await expect(page.getByTestId('pair-error')).toHaveText('That is not a Bosun pairing link.')
    const link = host.link()
    await page.getByTestId('pair-link').fill(link.replace(/code=.*/, `code=${'0'.repeat(64)}`))
    await page.getByTestId('pair-add').tap()
    await expect(page.getByTestId('pair-error')).toContainText('refused')
    await page.getByTestId('pair-link').fill(link)
    await page.getByTestId('pair-add').tap()
    await expect(page.getByTestId('home')).toBeVisible()
    const devices = rpc<{ name: string; online: boolean }[]>('device.list')
    expect(devices.map((d) => [d.name, d.online])).toEqual([['Bosun on iPhone', true]])
    // The token it keeps is its own, not the link's code.
    const saved = await page.evaluate(() => JSON.parse(localStorage.getItem('bosun.hosts') ?? '[]') as { url: string; token: string }[])
    expect(saved).toHaveLength(1)
    expect(saved[0]!.token).toMatch(/^[A-Za-z0-9]{64}$/)
    expect(link).not.toContain(saved[0]!.token)

    // ---- Home ----
    const home = page.getByTestId('home')
    await expect(home.getByTestId('need')).toHaveCount(1)
    await expect(home.getByTestId('need')).toContainText('Renew the domain')
    await expect(page.getByTestId('badge')).toHaveText('1')
    // One section at a time, picked from a strip of chips; at first a chip a kind that has something.
    const chip = (name: string) => home.locator(`[data-testid="home-section-chip"][data-section="${name}"]`)
    const section = home.getByTestId('home-section')
    const chips = () => home.getByTestId('home-section-chip').evaluateAll((els) => els.map((e) => e.getAttribute('data-section')))
    expect(await chips()).toEqual(['Projects', 'Bots', 'Automations', 'Groups'])
    await expect(section.locator('[data-testid="project-row"][data-project="Harbor"]')).toBeVisible()
    await chip('Bots').tap()
    await expect(section.getByTestId('bot-row')).toHaveText([/Ada/, /Juno/])
    await chip('Automations').tap()
    await expect(section.getByTestId('bot-row')).toHaveText([/Nightwatch/])
    await chip('Groups').tap()
    await expect(section.locator('[data-testid="group-row"][data-group="Launch"]')).toBeVisible()
    await chip('Projects').tap()
    // Every row and chip is a 44 pt touch target or more.
    const heights = await home.locator('[data-testid="need"], [data-testid="project-row"], [data-testid="home-section-chip"]').evaluateAll((els) => els.map((e) => e.getBoundingClientRect().height))
    expect(Math.min(...heights)).toBeGreaterThanOrEqual(44)

    // ---- the sections the owner made on the Mac, with their icons and folders ----
    const side = rpc<Record<string, unknown> & { sections: unknown[] }>('side.get', {})
    rpc('side.set', {
      ...side,
      sections: [{ id: 's_mine', name: 'Personal', kinds: [], icon: 'house' }, ...side.sections],
      folders: [{ id: 'f_home', name: 'Home', section: 's_mine' }],
      places: [{ key: `bot:${ada.id}`, section: 's_mine', folder: 'f_home' }, { key: `bot:${juno.id}`, section: 's_mine', folder: null }],
    })
    await expect.poll(chips).toEqual(['Personal', 'Projects', 'Bots', 'Automations', 'Groups'])
    await chip('Personal').tap()
    await expect(section).toHaveAttribute('data-section', 'Personal')
    await expect(section.getByTestId('home-folder')).toHaveText('Home')
    // Ada needs the owner, so its section's chip carries the amber dot.
    await expect(chip('Personal').getByTestId('home-section-needs')).toBeVisible()
    await expect(section.getByTestId('bot-row')).toHaveText([/Ada/, /Juno/])
    await shot(page, 'phone-sections.png')
    // An arranged section with nothing in it says so.
    await chip('Bots').tap()
    await expect(section.getByTestId('home-section-empty')).toHaveText('Nothing in Bots yet.')
    await chip('Personal').tap()

    // ---- chat: a reply streams, with a table, a chart and a PR card ----
    await home.locator('[data-testid="bot-row"][data-bot="Ada"]').tap()
    await expect(page.getByTestId('chat')).toHaveAttribute('data-chat', 'Ada')
    await say(page, 'Give me a status report')
    const reply = page.locator('[data-role="bot"]').last()
    await expect(reply).toHaveAttribute('data-status', 'streaming')
    await expect(reply).toHaveAttribute('data-status', 'done')
    await expect(reply).toContainText('Two of three tasks are moving')
    await expect(reply.locator('[data-block="table"]')).toContainText('Sign-in flow')
    await expect(reply.locator('[data-block="chart"]')).toBeVisible()
    await expect(reply.locator('[data-block="pr"]')).toContainText('Add sign-in flow')
    await blocksFit(page)
    // Nothing makes the chat scroll sideways.
    expect(await page.getByTestId('messages').evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)

    // A decision card, answered with one tap.
    await say(page, 'Should we ship?')
    const decision = page.locator('[data-block="decision"]').last()
    await expect(decision).toContainText('Ship the sign-in flow today?')
    await expect(page.getByTestId('screen-subtitle')).toHaveText('Needs you')
    await blocksFit(page)
    await shot(page, 'm17-chat.png')
    await decision.getByRole('button', { name: 'Ship it' }).tap()
    await expect(decision).toHaveAttribute('data-answered', 'true')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('Going with "Ship it".')

    // A card made before the words that explain it is still drawn after them, and long options
    // wrap inside the card.
    const ask = { question: 'The repo has no commits yet, so a worker cannot branch from it. Can I make a first commit of the current files on main?', options: ['Yes, commit index.html, README.md and screenshot.png on main', 'No, wait'] }
    await say(page, `[[do:card_ask ${JSON.stringify(ask)}]][[say:One thing first: I have asked whether I can make a first commit.]]`)
    const asked = page.locator('[data-role="bot"]').last()
    await expect(asked).toContainText('One thing first')
    await expect(asked.locator('[data-block="decision"]')).toContainText('Can I make a first commit')
    const words = await asked.getByText('One thing first').boundingBox()
    const card = await asked.locator('[data-block="decision"]').boundingBox()
    expect(card!.y).toBeGreaterThan(words!.y + words!.height - 1)
    await blocksFit(page)
    await asked.locator('[data-block="decision"]').scrollIntoViewIfNeeded()
    await shot(page, 'm17-card-after-text.png')
    // Answering starts the next reply, so the card is found by itself from here on.
    const firstCommit = page.locator('[data-block="decision"]').last()
    await firstCommit.getByRole('button', { name: 'No, wait' }).tap()
    await expect(firstCommit).toHaveAttribute('data-answered', 'true')

    // An approval card: the turn waits until the owner allows it.
    await say(page, '[[permission:Bash {"command":"rm -rf build"}]]')
    const approval = page.locator('[data-block="approval"]').last()
    await expect(approval).toContainText('rm -rf build')
    await blocksFit(page)
    await approval.getByRole('button', { name: 'Allow once' }).tap()
    await expect(approval).toHaveAttribute('data-decided', 'true')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('allowed')

    // A photo from the library goes to the host and attaches to the message.
    await page.getByTestId('attach-input').setInputFiles({ name: 'whiteboard.png', mimeType: 'image/png', buffer: PNG })
    await expect(page.getByTestId('attached')).toContainText('whiteboard.png')
    await say(page, 'What does this say?')
    // A picture shows as a picture in the owner's bubble, kept by the host as a shot.
    await expect(page.locator('[data-role="user"]').last().locator('img[data-block="image"]')).toHaveAttribute('alt', 'whiteboard.png')
    const sent = rpc<{ role: string; blocks: { type: string; url?: string; alt?: string }[] }[]>('chat.messages', { chat_id: ada.chat_id }).filter((m) => m.role === 'user').pop()!
    const pic = sent.blocks.find((b) => b.type === 'image')!
    expect(pic.alt).toBe('whiteboard.png')
    expect(pic.url!.startsWith('bosun-shot:')).toBe(true)
    await expect(page.locator('[data-role="bot"]').last()).toHaveAttribute('data-status', 'done')

    // ---- a card that arrives elsewhere: banner, badge, Needs you ----
    await page.getByTestId('back').tap()
    await expect(home).toBeVisible()
    rpc('chat.send', { chat_id: night.chat_id, text: '[[do:card_ask {"question":"Restart the nightly build?","options":["Restart","Leave it"]}]]' })
    const banner = page.getByTestId('banner')
    await expect(banner).toContainText('Nightwatch needs you')
    await expect(banner).toContainText('Restart the nightly build?')
    await expect(page.getByTestId('badge')).toHaveText('2')
    await expect(home.locator('[data-testid="need"][data-kind="card"]')).toContainText('Restart the nightly build?')
    await chip('Automations').tap()
    await expect(home.locator('[data-testid="bot-row"][data-bot="Nightwatch"]')).toHaveAttribute('data-status', 'waiting')
    await shot(page, 'm17-banner.png')
    await banner.tap()
    await expect(page.getByTestId('chat')).toHaveAttribute('data-chat', 'Nightwatch')
    await page.locator('[data-block="decision"]').getByRole('button', { name: 'Leave it' }).tap()
    await expect(page.locator('[data-block="decision"]')).toHaveAttribute('data-answered', 'true')
    await page.getByTestId('back').tap()
    await expect(page.getByTestId('badge')).toHaveText('1')

    // Pull to refresh reads everything again.
    rpc('item.add', { bot_id: juno.id, title: 'Sign the lease', status: 'needs_you' })
    await home.evaluate(async (el) => {
      const touch = (type: string, y: number): void => {
        const t = new Touch({ identifier: 1, target: el, clientX: 195, clientY: y })
        el.dispatchEvent(new TouchEvent(type, { touches: type === 'touchend' ? [] : [t], changedTouches: [t], bubbles: true }))
      }
      touch('touchstart', 200)
      for (let y = 220; y <= 420; y += 40) touch('touchmove', y)
      touch('touchend', 420)
    })
    await expect(home).toHaveAttribute('data-refreshing', 'true')
    await expect(home).toHaveAttribute('data-refreshing', 'false')
    await expect(home.getByTestId('need')).toHaveCount(2)
    await shot(page, 'm17-home.png')

    // ---- a group: "@" offers its members ----
    await chip('Groups').tap()
    await home.locator('[data-testid="group-row"][data-group="Launch"]').tap()
    await page.getByTestId('composer').pressSequentially('Ready? @')
    // Members first, then everyone, then the host's other bots and projects.
    await expect(page.getByTestId('mention')).toHaveText([/Ada/, /Juno/, /Everyone/, /Nightwatch/, /Harbor/])
    await page.getByTestId('mention').filter({ hasText: 'Juno' }).tap()
    await expect(page.getByTestId('composer')).toHaveValue('Ready? @Juno ')
    await page.getByTestId('send').tap()
    await expect(page.locator('[data-role="bot"]').last()).toContainText('Ready?')
    await expect(page.locator('[data-role="bot"]').last()).toContainText('Juno')
    await page.getByTestId('back').tap()

    // ---- a bot's own chat: "@" tags another bot or a project, sent as a chip ----
    await chip('Personal').tap()
    await home.locator('[data-testid="bot-row"][data-bot="Ada"]').tap()
    await page.getByTestId('composer').pressSequentially('Ask @har')
    await expect(page.getByTestId('mention')).toHaveText([/Harbor\s*Project/])
    for (const theme of ['light', 'dark']) {
      await page.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
      await shot(page, `mention-picker-phone-${theme}.png`)
    }
    await page.getByTestId('mention').tap()
    await expect(page.getByTestId('composer')).toHaveValue('Ask @Harbor ')
    await page.getByTestId('composer').pressSequentially('for the release date')
    await page.getByTestId('send').tap()
    await expect(page.locator('[data-role="user"]').last().getByTestId('mention-chip')).toHaveText(['@Harbor'])
    for (const theme of ['light', 'dark']) {
      await page.evaluate((th) => document.documentElement.setAttribute('data-theme', th), theme)
      await shot(page, `mention-chips-phone-${theme}.png`)
    }
    await page.evaluate(() => document.documentElement.removeAttribute('data-theme'))
    await page.getByTestId('back').tap()

    // ---- a project: its worker, the worker's changes and its terminal ----
    await chip('Projects').tap()
    await home.locator('[data-testid="project-row"][data-project="Harbor"]').tap()
    const project = page.getByTestId('project')
    await expect(project.getByTestId('project-workers')).toContainText('No workers')
    await project.getByTestId('project-chat').tap()
    await say(page, 'Start a worker to add release notes')
    await expect(page.locator('[data-block="worker"]')).toHaveAttribute('data-status', 'working')
    await blocksFit(page)
    await shot(page, 'm17-worker-card.png')
    await page.getByTestId('chat').getByTestId('back').tap()
    const worker = project.getByTestId('worker')
    await expect(worker).toHaveAttribute('data-status', 'working')
    await expect(worker).toContainText('bosun/add-release-notes')
    await worker.getByTestId('worker-terminal').tap()
    await expect(page.getByTestId('terminal')).toBeVisible()
    await expect(page.getByTestId('terminal').getByTestId('screen-subtitle')).toContainText('Running')
    await page.getByTestId('terminal').getByTestId('back').tap()
    await expect(worker).toHaveAttribute('data-status', 'done', { timeout: 20_000 })
    await expect(worker.getByTestId('worker-stat')).toContainText('1 not committed')
    await shot(page, 'm17-project.png')
    await worker.getByTestId('worker-diff').tap()
    const diff = page.getByTestId('diff')
    await expect(diff.locator('[data-testid="diff-file"][data-path="notes.txt"]')).toBeVisible()
    await expect(diff.locator('[data-testid="diff-line"][data-kind="+"]')).toContainText('done')
    await expect(diff.getByTestId('screen-subtitle')).toHaveText('1 file · +1 −0')
    await shot(page, 'm17-diff.png')
    await diff.getByTestId('back').tap()
    // The desktop panel's modes, as a strip: Files reads the project, Terminal lists the workers'.
    await project.locator('[data-testid="project-modes"] [data-mode="files"]').tap()
    await project.locator('[data-testid="file-entry"][data-path="README.md"]').tap()
    await expect(project.getByTestId('file-text')).toContainText('# harbor')
    await shot(page, 'phone-project-files.png')
    await project.getByTestId('files-up').tap()
    await project.locator('[data-testid="project-modes"] [data-mode="terminal"]').tap()
    await expect(project.getByTestId('terminal-row')).toContainText('add release notes')
    await project.locator('[data-testid="project-modes"] [data-mode="overview"]').tap()
    await project.getByTestId('back').tap()
    await expect(home).toBeVisible()

    // ---- a worker that needs the owner: on Home, and a card in the chat answered with a tap ----
    const paint = { name: 'Paint', task: 'paint [[permission:Bash npm run build -- --mode production --outDir dist/release]] [[sleep:60000]]' }
    rpc('chat.send', { chat_id: harbor.bot.chat_id, text: `[[do:worker_start ${JSON.stringify(paint)}]]` })
    const asks = home.locator('[data-testid="need"][data-kind="card"]').filter({ hasText: 'Worker Paint wants to run a command' })
    await expect(asks).toBeVisible()
    await chip('Projects').tap()
    const harborRow = home.locator('[data-testid="project-row"][data-project="Harbor"]')
    await expect(harborRow).toContainText('Needs you')
    await expect(harborRow.locator('svg[data-state]')).toHaveAttribute('data-state', 'confused')
    await shot(page, 'worker-asks-home.png')
    await asks.tap()
    const permission = page.locator('[data-block="approval"]').last()
    await expect(permission).toContainText('npm run build')
    await blocksFit(page)
    await shot(page, 'worker-asks-phone.png')
    await permission.getByRole('button', { name: 'Allow' }).tap()
    await expect(permission).toContainText('Allowed')
    await page.getByTestId('chat').getByTestId('back').tap()
    await expect(asks).toHaveCount(0)
    await expect(harborRow).not.toContainText('Needs you')
    for (const w of rpc<{ id: string; name: string }[]>('worker.list', {})) if (w.name === 'Paint') rpc('worker.stop', { id: w.id })

    // ---- usage: this month, today, a budget bar ----
    rpc('budget.set', { scope: 'bot', scope_id: ada.id, daily_usd: 2 })
    rpc('chat.send', { chat_id: ada.chat_id, text: '[[do:usage_record {"provider":"speechco","what":"speech","cost_usd":1.7}]]' })
    await page.getByTestId('tab-usage').tap()
    const usage = page.getByTestId('usage')
    await expect(usage.getByTestId('usage-month')).toHaveText('$1.70')
    await expect(usage.getByTestId('usage-today')).toHaveText('$1.70')
    const bar = usage.locator('[data-testid="usage-budget"][data-bot="Ada"]').getByTestId('usage-budget-bar')
    await expect(bar).toHaveAttribute('data-state', 'warn')
    await expect(bar).toContainText('$1.70 of $2.00')
    await expect(usage.locator('[data-testid="usage-bot"][data-name="Ada"]')).toContainText('$1.70')
    await shot(page, 'm17-usage.png')

    // ---- settings: theme, and the host as this phone sees it ----
    await page.getByTestId('tab-settings').tap()
    await expect(page.locator('[data-testid="host-row"][data-host="Studio"]')).toHaveAttribute('data-state', 'open')
    await page.getByTestId('theme-light').tap()
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
    await page.getByTestId('theme-dark').tap()

    // The app comes back paired after a reload, without the link.
    await page.reload()
    await expect(page.getByTestId('home').locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()

    // Revoked on the host: the phone says so. Removing the host returns to pairing.
    const device = rpc<{ id: string }[]>('device.list')[0]!
    rpc('device.revoke', { id: device.id })
    await expect(page.getByTestId('home-offline')).toContainText('no longer accepts this phone')
    await page.getByTestId('tab-settings').tap()
    await page.getByTestId('host-remove').tap()
    await page.getByTestId('host-remove').tap()
    await expect(page.getByTestId('pair')).toBeVisible()
    expect(await page.evaluate(() => localStorage.getItem('bosun.hosts'))).toBe('[]')
  } finally {
    host.stop()
    rmSync(tmp, { recursive: true, force: true })
  }
})

test('the main bot is first on Home, and its cards are answered from the phone', async ({ page }) => {
  const host = await daemon('Studio')
  const { rpc } = host
  try {
    const main = rpc<{ id: string; chat_id: string }>('bot.create', { name: 'Bosun', colour: '#44e3ff', kind: 'main' })
    rpc('bot.create', { name: 'Ada', colour: '#ff7ab6', kind: 'personal' })
    rpc('bot.create', { name: 'Old notes', colour: '#2fd9c4', kind: 'personal' })
    await page.goto('/')
    await page.getByTestId('pair-link').fill(host.link())
    await page.getByTestId('pair-add').tap()
    const home = page.getByTestId('home')
    await expect(home).toBeVisible()

    // It has its own place above everything else, and is not repeated among the bots.
    const row = home.getByTestId('home-main').getByTestId('main-row')
    await expect(row).toContainText('Bosun')
    await expect(row).toContainText('Manages your projects, bots and groups')
    await expect(home.locator('[data-testid="home-section"][data-section="Bots"]').getByTestId('bot-row')).toHaveText([/Ada/, /Old notes/])
    const first = await row.boundingBox()
    const bots = await home.locator('[data-testid="home-section"][data-section="Bots"]').boundingBox()
    expect(first!.y).toBeLessThan(bots!.y)

    // Ask it to delete a bot: the card comes up in its chat, and Allow on the phone does it.
    await row.tap()
    await say(page, '[[show:bot_delete {"bot":"Old notes"}]][[say:I have asked you to confirm deleting Old notes.]]')
    const card = page.locator('[data-block="approval"]').last()
    await expect(card).toContainText('Delete the bot Old notes')
    await expect(card.getByRole('button')).toHaveText(['Allow', 'Deny'])
    await blocksFit(page)
    await shot(page, 'main-phone-card.png')
    expect(rpc<unknown[]>('bot.list')).toHaveLength(3)
    await card.getByRole('button', { name: 'Allow' }).tap()
    await expect(page.locator('[data-role="bot"]').last()).toContainText('Deleted the bot Old notes')
    expect(rpc<{ name: string }[]>('bot.list').map((b) => b.name).sort()).toEqual(['Ada', 'Bosun'])
    expect(main.id).toBeTruthy()
  } finally {
    host.stop()
  }
})
