import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openHeroEdit, openSection, ROOT, say, shot, openMode } from './helpers'

interface BotRow {
  id: string
  name: string
  kind: string
  colour: string
  instructions: string
  model: string | null
  approval_mode: string
  settings: Record<string, unknown>
}
const FAKE = join(ROOT, 'target/debug/bosun-fake-harness')

test('a new bot comes from a two-step flow and says hello', async () => {
  const t = await launch()
  const { page, rpc } = t
  try {
    // Step one: what kind. A project manager is not on offer here; a link leads to projects.
    await page.getByTestId('empty-new-bot').click()
    const kinds = page.getByTestId('create-bot-kind')
    await expect(kinds.locator('[data-kind]')).toHaveCount(2)
    await expect(kinds.locator('[data-kind="project"]')).toHaveCount(0)
    await expect(kinds).toContainText('Personal')
    await expect(kinds).toContainText('Automation')
    await expect(page.getByTestId('open-new-project')).toBeVisible()

    // Step two: who it is. Back returns to the kinds.
    await kinds.locator('[data-kind="automation"]').click()
    await expect(page.getByTestId('create-bot')).toHaveAttribute('data-kind', 'automation')
    await page.getByTestId('create-bot-back').click()
    await page.getByTestId('create-bot-kind').locator('[data-kind="personal"]').click()
    const form = page.getByTestId('create-bot')
    await expect(form.locator('[data-template]')).toHaveText(['Researcher', 'Assistant', 'Blank'])
    await expect(form.locator('[data-template="researcher"]')).toHaveAttribute('aria-checked', 'true')
    await expect(form.locator('[data-colour]')).toHaveCount(9)
    await expect(page.getByTestId('create-bot-submit')).toBeDisabled()
    await page.getByTestId('bot-name').fill('Scout')
    await form.locator('[data-colour="Violet"]').click()
    await expect(form.locator('[data-colour="Violet"]')).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByTestId('create-bot-harness')).toHaveValue('')
    await expect(page.getByTestId('create-bot-submit')).toBeEnabled()
    // The face eases to its new colour.
    if (process.env.BOSUN_SHOTS) await page.waitForTimeout(900)
    await shot(page, 'm11-new-bot.png')
    await page.getByTestId('create-bot-submit').click()

    // Its chat opens and it speaks first.
    await expect(page.getByTestId('chat-title')).toHaveText('Scout')
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toContainText("Hello. I'm ready when you are.")
    const scout = rpc<BotRow[]>('bot.list')[0]
    expect(scout).toMatchObject({ name: 'Scout', kind: 'personal', approval_mode: 'ask' })
    expect(scout.instructions).toContain('researcher')

    // An automation from a template: its routine is there, paused.
    await page.getByTestId('new-menu').click()
    await page.getByTestId('new-bot').click()
    await page.getByTestId('create-bot-kind').locator('[data-kind="automation"]').click()
    await expect(form.locator('[data-template]')).toHaveText(['Watcher', 'Daily report', 'Blank'])
    await page.getByTestId('bot-name').fill('Lookout')
    await form.locator('[data-template="daily-report"]').click()
    await expect(page.getByTestId('template-line')).toContainText('09:00')
    await form.locator('[data-mode="auto"]').click()
    await page.getByTestId('create-bot-submit').click()
    await expect(page.getByTestId('chat-title')).toHaveText('Lookout')
    await expect(page.locator('[data-role="bot"][data-status="done"]')).toContainText("Hello. I'm ready when you are.")
    const lookout = rpc<BotRow[]>('bot.list').find((b) => b.name === 'Lookout')
    expect(lookout).toMatchObject({ kind: 'automation', approval_mode: 'auto' })
    expect(rpc<{ name: string; active: boolean }[]>('routine.list', { bot_id: lookout?.id })).toMatchObject([{ name: 'Daily report', active: false }])
  } finally {
    await t.close()
  }
})

test('every settings section saves and survives a restart', async () => {
  const repo = mkdtempSync(join(tmpdir(), 'bosun-e2e-repo-'))
  const git = (...args: string[]) => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')
  const accounts = mkdtempSync(join(tmpdir(), 'bosun-e2e-accounts-'))

  let t = await launch()
  try {
    let { page, rpc } = t
    const atlas = rpc<BotRow>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    rpc('account.add', { name: 'main', harness: 'fake', config_dir: join(accounts, 'main') })
    const spare = rpc<{ id: string }>('account.add', { name: 'spare', harness: 'fake', config_dir: join(accounts, 'spare') })
    const key = rpc<{ id: string }>('vault.add', { kind: 'api_key', name: 'Echo key', origin: 'http://127.0.0.1:9', secret: 'fake-secret' })
    rpc('memory.write', { bot_id: atlas.id, text: '- likes tea\n- lives in Lisbon\n' })
    const bot = (): BotRow => rpc<BotRow>('bot.get', { id: atlas.id })
    const section = (id: string) => openSection(page, id)

    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await openMode(page, 'overview')
    expect(await page.getByTestId('panel').locator('[data-testid="panel-section"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-section')))).toEqual([
      'agent', 'instructions', 'memory', 'skills', 'approvals', 'vault', 'routines', 'usage', 'danger',
    ])

    // The header: name and colour are edited in place, under the face.
    await openHeroEdit(page)
    await page.getByTestId('bot-settings-name').fill('Atlas Prime')
    await page.getByTestId('bot-settings-name').blur()
    await page.locator('[data-colour="Violet"]').click()
    await page.getByTestId('hero-edit-done').click()
    await expect(page.locator('[data-testid="bot-row"][data-bot="Atlas Prime"]')).toBeVisible()

    // Agent: model and effort, and a sign-in of its own.
    await section('agent')
    await page.getByTestId('bot-run').click()
    const runMenu = page.getByTestId('bot-run-menu')
    await runMenu.getByTestId('quick-model-input').fill('fake-2')
    await page.keyboard.press('Enter')
    await runMenu.locator('[data-effort="high"]').click()
    await page.keyboard.press('Escape')
    await page.getByTestId('bot-signin-pin').check()
    await page.getByTestId('bot-signin-pin-select').selectOption(spare.id)
    await expect.poll(() => bot()).toMatchObject({ name: 'Atlas Prime', model: 'fake-2', account: spare.id, settings: { effort: 'high' } })

    // Instructions: written in a sheet over the chat, with a preview; the fold shows the start.
    await section('instructions')
    await page.getByTestId('instructions-edit').click()
    const sheet = page.getByTestId('settings-sheet')
    await expect(sheet).toHaveAttribute('data-sheet', 'Instructions')
    await page.getByTestId('bot-instructions').fill('# Job\n\nKeep **short** notes.')
    await page.getByTestId('bot-instructions').blur()
    await page.getByTestId('instructions-show').click()
    await expect(page.getByTestId('instructions-preview').locator('h1')).toHaveText('Job')
    await expect(page.getByTestId('instructions-preview').locator('strong')).toHaveText('short')
    await shot(page, 'sheet-instructions.png')
    await page.getByTestId('sheet-close').click()
    await expect(sheet).toHaveCount(0)
    await expect(page.getByTestId('instructions-peek').locator('strong')).toHaveText('short')

    // Memory: the fold says how much; the sheet reads it, forgets one line, adds and deletes a file.
    await section('memory')
    await expect(page.getByTestId('memory-section')).toContainText('2 lines')
    await page.getByTestId('memory-open').click()
    await expect(page.getByTestId('memory-text')).toHaveValue('- likes tea\n- lives in Lisbon\n')
    await page.getByTestId('memory-line').filter({ hasText: 'likes tea' }).getByTestId('memory-forget').click()
    await expect(page.getByTestId('memory-line')).toHaveCount(1)
    await expect.poll(() => rpc<string>('memory.read', { bot_id: atlas.id })).toBe('- lives in Lisbon\n')
    await page.getByTestId('memory-new-name').fill('people')
    await page.getByTestId('memory-add').click()
    await expect(page.getByTestId('memory-file')).toHaveText(['Main memory', 'people.md'])
    await page.getByTestId('memory-text').fill('Ana: sister')
    await page.getByTestId('memory-text').blur()
    await expect.poll(() => rpc<string>('memory.read', { bot_id: atlas.id, name: 'people.md' })).toBe('Ana: sister')
    await page.getByTestId('memory-delete').click()
    await page.getByTestId('memory-delete').click()
    await expect(page.getByTestId('memory-file')).toHaveCount(1)
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('settings-sheet')).toHaveCount(0)

    // Skills and tools: the bot takes items from the Library, a switch for each. Making and
    // setting them up is the Library's (library.spec.ts).
    rpc('library.skill.write', { name: 'deploy', text: '---\nname: deploy\ndescription: Run the release script.\n---\n\n# Deploy\n' })
    rpc('library.mcp.add', { server: { name: 'notes', command: `${FAKE} --mcp-server`, url: '', enabled: true, headers: [], env: [] } })
    await section('skills')
    await expect(page.getByTestId('bot-library-empty')).toBeVisible()
    await page.getByTestId('library-picker-open').click()
    await page.locator('[data-testid="library-picker-item"][data-name="deploy"]').click()
    await page.locator('[data-testid="library-picker-item"][data-name="notes"]').click()
    await expect(page.getByTestId('bot-library-item')).toHaveCount(2)
    await expect(page.getByTestId('bot-library-tokens')).toBeVisible()
    await page.locator('[data-testid="bot-library-item"][data-name="deploy"] [data-testid="bot-library-toggle"]').uncheck()
    const onNow = (): string[] => rpc<{ items: { item: { name: string; source: string }; on: boolean }[] }>('bot.library', { bot_id: atlas.id }).items.filter((i) => i.on && i.item.source !== 'builtin').map((i) => i.item.name)
    await expect.poll(onNow).toEqual(['notes'])
    // Switched off, it stays in the list while the page is open, so a slip is one click back.
    await expect(page.getByTestId('bot-library-item')).toHaveCount(2)

    // Routines: the form says in words what a schedule means and when it next runs.
    await section('routines')
    await page.getByTestId('routine-new').click()
    await page.getByTestId('routine-name').fill('Morning')
    await page.getByTestId('routine-prompt').fill('Say good morning. [[say:Good morning.]]')
    await expect(page.getByTestId('cron-words')).toHaveText('Weekdays at 09:00')
    await expect(page.getByTestId('cron-next')).toHaveCount(3)
    await page.getByTestId('routine-cron').fill('every day')
    await expect(page.getByTestId('cron-preview')).toHaveAttribute('data-valid', 'false')
    await expect(page.getByTestId('cron-next')).toHaveCount(0)
    await page.getByTestId('routine-cron').fill('30 7 * * 1')
    await expect(page.getByTestId('cron-words')).toHaveText('Every Monday at 07:30')
    await expect(page.getByTestId('cron-next')).toHaveCount(3)
    await page.getByTestId('routine-approval').selectOption('never')
    await shot(page, 'm11-routine-form.png')
    await page.getByTestId('routine-save').click()
    await expect(page.getByTestId('settings-sheet')).toHaveCount(0)
    const row = page.getByTestId('routine').filter({ hasText: 'Morning' })
    // A week away reads as a date ("Dec 21"), sooner as "in …": both are right, by today's date.
    await expect(row.getByTestId('routine-when')).toHaveText(/^(in |[A-Z][a-z]{2} \d{1,2})/)
    expect(rpc<{ name: string; approval_mode: string; triggers: unknown[] }[]>('routine.list', { bot_id: atlas.id })).toMatchObject([
      { name: 'Morning', approval_mode: 'never', triggers: [{ type: 'cron', expr: '30 7 * * 1' }] },
    ])
    // Edit keeps what was saved; run now runs it.
    await row.getByRole('button', { name: /Morning/ }).click()
    await row.getByTestId('routine-edit').click()
    await expect(page.getByTestId('routine-cron')).toHaveValue('30 7 * * 1')
    await expect(page.getByTestId('routine-approval')).toHaveValue('never')
    await page.getByTestId('routine-cancel').click()
    await expect(page.getByTestId('settings-sheet')).toHaveCount(0)
    await row.getByTestId('routine-run').click()
    await expect.poll(() => rpc<{ status: string }[]>('run.list', {}).map((r) => r.status)).toEqual(['done'])

    // Vault access: only the ticked entries.
    await section('vault')
    await page.getByTestId('vault-some').click()
    await page.locator('[data-testid="vault-allow"][data-entry="Echo key"]').check()
    await expect.poll(() => bot().settings.vault_allow).toEqual([key.id])

    // Approvals: the mode and a block rule.
    await section('approvals')
    await page.locator('[data-mode="never"]').click()
    // The tool is picked from the agent's own, each with what it does.
    await page.getByTestId('rule-tool').click()
    const bash = page.getByTestId('rule-tool-list').locator('[data-value="Bash"]')
    await expect(bash).toContainText('Run shell commands')
    await bash.click()
    await expect(page.getByTestId('rule-tool')).toHaveValue('Bash')
    await page.getByTestId('rule-kind').selectOption('block')
    await page.getByTestId('rule-add').click()
    await expect(page.locator('[data-testid="approval-rule"][data-tool="Bash"]')).toHaveAttribute('data-rule', 'block')
    expect(bot().approval_mode).toBe('never')

    // A project manager: the same folds plus Project, and its worker defaults in the Workers fold.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await openMode(page, 'overview')
    await expect(page.locator('[data-testid="panel-section"][data-section="project"]')).toHaveCount(1)
    await section('workers')
    const pm = (): BotRow => rpc<BotRow[]>('bot.list').find((b) => b.kind === 'project') as BotRow
    await page.getByTestId('worker-harness').selectOption('fake')
    // The harness change saves and the fold re-reads; type the model only after that, or the re-read clears it.
    await expect.poll(() => pm().settings.worker_harness).toBe('fake')
    await page.getByTestId('worker-model').fill('fake-worker-9')
    await page.getByTestId('worker-model').blur()
    await page.getByTestId('max-workers').fill('1')
    await page.getByTestId('max-workers').blur()
    await expect.poll(() => pm().settings).toMatchObject({ worker_harness: 'fake', worker_model: 'fake-worker-9', max_workers: 1 })
    await shot(page, 'm11-settings.png')
    // Its next worker uses them, and a second one waits its turn.
    await openMode(page, 'overview')
    await say(page, '[[do:worker_start {"name":"probe","task":"hold on [[sleep:6000]]"}]] [[show:worker_start {"name":"second","task":"wait"}]]')
    await expect(page.getByTestId('messages')).toContainText('the owner set the limit to 1')
    const worker = rpc<{ id: string; harness: string }[]>('worker.list', {})
    expect(worker).toMatchObject([{ harness: 'fake' }])
    await expect.poll(() => rpc<string>('worker.read', { id: worker[0].id })).toContain('Model: fake-worker-9')
    rpc('worker.stop', { id: worker[0].id })

    // Quit and start again: everything is as it was left.
    t = await t.restart()
    ;({ page, rpc } = t)
    await page.locator('[data-testid="bot-row"][data-bot="Atlas Prime"]').click()
    await openMode(page, 'overview')
    await openHeroEdit(page)
    await expect(page.getByTestId('bot-settings-name')).toHaveValue('Atlas Prime')
    await expect(page.locator('[data-colour="Violet"]')).toHaveAttribute('aria-checked', 'true')
    await page.getByTestId('hero-edit-done').click()
    await section('agent')
    await expect(page.getByTestId('bot-run')).toHaveAttribute('data-model', 'fake-2')
    await expect(page.getByTestId('bot-run')).toHaveAttribute('data-thinking', 'high')
    await expect(page.getByTestId('bot-signin-pin')).toBeChecked()
    await expect(page.getByTestId('bot-signin-pin-select')).toHaveValue(spare.id)
    await section('instructions')
    await page.getByTestId('instructions-edit').click()
    await expect(page.getByTestId('bot-instructions')).toHaveValue('# Job\n\nKeep **short** notes.')
    await page.getByTestId('sheet-close').click()
    await section('memory')
    await page.getByTestId('memory-open').click()
    await expect(page.getByTestId('memory-text')).toHaveValue('- lives in Lisbon\n')
    await page.getByTestId('sheet-close').click()
    await section('skills')
    await expect(page.getByTestId('bot-library-item')).toHaveCount(1)
    await expect(page.locator('[data-testid="bot-library-item"][data-name="notes"] [data-testid="bot-library-toggle"]')).toBeChecked()
    await section('routines')
    await expect(page.getByTestId('routine').filter({ hasText: 'Morning' })).toBeVisible()
    await section('vault')
    await expect(page.locator('[data-testid="vault-allow"][data-entry="Echo key"]')).toBeChecked()
    await section('approvals')
    await expect(page.locator('[data-mode="never"]')).toHaveAttribute('aria-checked', 'true')
    await expect(page.locator('[data-testid="approval-rule"][data-tool="Bash"]')).toHaveAttribute('data-rule', 'block')
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await openMode(page, 'overview')
    await section('workers')
    await expect(page.getByTestId('worker-harness')).toHaveValue('fake')
    await expect(page.getByTestId('worker-model')).toHaveValue('fake-worker-9')
    await expect(page.getByTestId('max-workers')).toHaveValue('1')
  } finally {
    await t.close()
    rmSync(repo, { recursive: true, force: true })
    rmSync(accounts, { recursive: true, force: true })
  }
})
