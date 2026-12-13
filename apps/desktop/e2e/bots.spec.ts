import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, ROOT, say, shot } from './helpers'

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
    rpc('account.add', { name: 'main', harness: 'fake', config_dir: join(accounts, 'main'), fallback_order: 0 })
    rpc('account.add', { name: 'spare', harness: 'fake', config_dir: join(accounts, 'spare'), fallback_order: 1 })
    rpc('account.add', { name: 'third', harness: 'fake', config_dir: join(accounts, 'third'), fallback_order: 2 })
    const key = rpc<{ id: string }>('vault.add', { kind: 'api_key', name: 'Echo key', origin: 'http://127.0.0.1:9', secret: 'fake-secret' })
    rpc('memory.write', { bot_id: atlas.id, text: '- likes tea\n- lives in Lisbon\n' })
    const bot = (): BotRow => rpc<BotRow>('bot.get', { id: atlas.id })
    const section = (id: string) => openSection(page, id)

    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await page.getByTestId('open-bot-settings').click()
    await expect(page.getByTestId('settings-nav').locator('[data-section]')).toHaveText([
      'Profile', 'Agent', 'Instructions', 'Memory', 'Skills and tools', 'Routines', 'Vault access', 'Approvals', 'Usage and budget', 'Danger',
    ])

    // Profile.
    await page.getByTestId('bot-settings-name').fill('Atlas Prime')
    await page.getByTestId('bot-settings-name').blur()
    await page.locator('[data-colour="Violet"]').click()
    await expect(page.locator('[data-testid="bot-row"][data-bot="Atlas Prime"]')).toBeVisible()

    // Agent: model, effort, account and the accounts to fall back to.
    await section('agent')
    await page.getByTestId('bot-run').click()
    const runMenu = page.getByTestId('bot-run-menu')
    await runMenu.locator('[data-col="account"] button').filter({ hasText: 'main' }).click()
    await runMenu.getByTestId('quick-model-input').fill('fake-2')
    await page.keyboard.press('Enter')
    await runMenu.locator('[data-effort="high"]').click()
    await page.locator('[data-testid="fallback-account"][data-account="spare"]').check()
    await expect.poll(() => bot()).toMatchObject({ name: 'Atlas Prime', model: 'fake-2', settings: { effort: 'high', fallback_accounts: ['spare'] } })

    // Instructions, with a preview.
    await section('instructions')
    await page.getByTestId('bot-instructions').fill('# Job\n\nKeep **short** notes.')
    await page.getByTestId('bot-instructions').blur()
    await page.getByTestId('instructions-show').click()
    await expect(page.getByTestId('instructions-preview').locator('h1')).toHaveText('Job')
    await expect(page.getByTestId('instructions-preview').locator('strong')).toHaveText('short')

    // Memory: read it, forget one line, add and delete a second file.
    await section('memory')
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

    // Skills and tools: a skill written and switched off, an MCP server added and tested.
    await section('skills')
    await page.getByTestId('skill-new-name').fill('Deploy')
    await page.getByTestId('skill-add').click()
    await expect(page.getByTestId('skill-text')).toHaveValue('# Deploy\n\n')
    await page.getByTestId('skill-text').fill('# Deploy\n\nRun the release script.\n')
    await page.getByTestId('skill-text').blur()
    await expect(page.getByTestId('skill')).toContainText('Run the release script.')
    await page.getByTestId('skill-toggle').uncheck()
    await expect.poll(() => rpc<{ name: string; enabled: boolean }[]>('skill.list', { bot_id: atlas.id })).toMatchObject([{ name: 'deploy.md', enabled: false }])
    await page.getByTestId('mcp-name').fill('notes')
    await page.getByTestId('mcp-target').fill(`${FAKE} --mcp-server`)
    await page.getByTestId('mcp-add').click()
    await expect(page.getByTestId('mcp-server')).toHaveCount(1)
    await page.getByTestId('mcp-test').click()
    await expect(page.getByTestId('mcp-result')).toHaveText('Connected to fake-mcp: 1 tool (ping)')
    await page.getByTestId('mcp-name').fill('bosun')
    await page.getByTestId('mcp-target').fill('https://example.invalid/mcp')
    await page.getByTestId('mcp-add').click()
    await expect(page.getByTestId('skills-error')).toContainText('bosun')
    await expect(page.getByTestId('mcp-server')).toHaveCount(1)

    // A server that needs a token: its setup text is pasted, the token goes to the vault, and the
    // test reaches the server with it. The bot's settings keep only the vault entry.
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
    await page.getByTestId('mcp-paste').fill(`claude mcp add --transport http --scope user nurb ${nurbUrl} --header "Authorization: Bearer fake-nurb-token"`)
    await expect(page.getByTestId('mcp-paste-note')).toHaveText('Read a URL server with 1 header; the secret goes in the vault.')
    await expect(page.getByTestId('mcp-name')).toHaveValue('nurb')
    await expect(page.getByTestId('mcp-target')).toHaveValue(nurbUrl)
    await expect(page.getByTestId('mcp-var-name')).toHaveValue('Authorization')
    await expect(page.getByTestId('mcp-var-secret')).toHaveAttribute('aria-pressed', 'true')
    await shot(page, 'mcp-paste.png')
    await page.getByTestId('mcp-add').click()
    const nurbRow = page.locator('[data-testid="mcp-server"][data-name="nurb"]')
    await expect(nurbRow.getByTestId('mcp-vars')).toHaveText('Authorization · 1 in the vault')
    await expect(page.getByTestId('mcp-var')).toHaveCount(0)
    await nurbRow.getByTestId('mcp-test').click()
    await expect(nurbRow.getByTestId('mcp-result')).toHaveText('Connected to nurb: 1 tool (build_part)')
    const saved = JSON.stringify(rpc<BotRow[]>('bot.list').find((b) => b.id === atlas.id)?.settings)
    expect(saved).toContain('"vault":"')
    expect(saved).not.toContain('fake-nurb-token')
    await shot(page, 'mcp-servers.png')
    // Changing it shows the kept secret as kept, not its value.
    await nurbRow.getByTestId('mcp-edit').click()
    await expect(page.getByTestId('mcp-var-value')).toHaveValue('')
    await expect(page.getByTestId('mcp-var-value')).toHaveAttribute('placeholder', 'Kept in the vault. Type to replace it.')
    await page.getByTestId('mcp-cancel').click()
    nurb.close()
    // A command server's secret variable is kept in the vault too, and the test starts it with it.
    await page.getByTestId('mcp-paste').fill(`claude mcp add tools -e TOOLS_TOKEN=fake-tools-token -- ${FAKE} --mcp-server`)
    await expect(page.getByTestId('mcp-var-secret')).toHaveAttribute('aria-pressed', 'true')
    await page.getByTestId('mcp-add').click()
    const toolsRow = page.locator('[data-testid="mcp-server"][data-name="tools"]')
    await expect(toolsRow.getByTestId('mcp-vars')).toHaveText('TOOLS_TOKEN · 1 in the vault')
    await toolsRow.getByTestId('mcp-test').click()
    await expect(toolsRow.getByTestId('mcp-result')).toHaveText('Connected to fake-mcp: 1 tool (ping)')
    expect(JSON.stringify(bot().settings)).not.toContain('fake-tools-token')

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
    const row = page.locator('[data-testid="settings-routine"][data-name="Morning"]')
    await expect(row.getByTestId('settings-routine-when')).toContainText('Next')
    expect(rpc<{ name: string; approval_mode: string; triggers: unknown[] }[]>('routine.list', { bot_id: atlas.id })).toMatchObject([
      { name: 'Morning', approval_mode: 'never', triggers: [{ type: 'cron', expr: '30 7 * * 1' }] },
    ])
    // Edit keeps what was saved; run now runs it.
    await row.getByTestId('settings-routine-edit').click()
    await expect(page.getByTestId('routine-cron')).toHaveValue('30 7 * * 1')
    await expect(page.getByTestId('routine-approval')).toHaveValue('never')
    await page.getByTestId('routine-cancel').click()
    await row.getByTestId('settings-routine-run').click()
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

    // A project manager: its sections sit under the project's, with Workers among them.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await page.getByTestId('tab-settings').click()
    await expect(page.getByTestId('settings-nav')).toContainText('Project manager')
    await section('workers')
    await page.getByTestId('worker-harness').selectOption('fake')
    await page.getByTestId('worker-model').fill('fake-worker-9')
    await page.getByTestId('worker-model').blur()
    await page.getByTestId('max-workers').fill('1')
    await page.getByTestId('max-workers').blur()
    const pm = (): BotRow => rpc<BotRow[]>('bot.list').find((b) => b.kind === 'project') as BotRow
    await expect.poll(() => pm().settings).toMatchObject({ worker_harness: 'fake', worker_model: 'fake-worker-9', max_workers: 1 })
    await shot(page, 'm11-settings.png')
    // Its next worker uses them, and a second one waits its turn.
    await page.getByTestId('tab-overview').click()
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
    await page.getByTestId('open-bot-settings').click()
    await section('profile')
    await expect(page.getByTestId('bot-settings-name')).toHaveValue('Atlas Prime')
    await expect(page.locator('[data-colour="Violet"]')).toHaveAttribute('aria-checked', 'true')
    await section('agent')
    await expect(page.getByTestId('bot-run')).toHaveAttribute('data-model', 'fake-2')
    await expect(page.getByTestId('bot-run')).toHaveAttribute('data-thinking', 'high')
    await expect(page.getByTestId('bot-run')).toHaveAttribute('aria-label', /main/)
    await expect(page.locator('[data-testid="fallback-account"][data-account="spare"]')).toBeChecked()
    await expect(page.locator('[data-testid="fallback-account"][data-account="third"]')).not.toBeChecked()
    await section('instructions')
    await expect(page.getByTestId('bot-instructions')).toHaveValue('# Job\n\nKeep **short** notes.')
    await section('memory')
    await expect(page.getByTestId('memory-text')).toHaveValue('- lives in Lisbon\n')
    await section('skills')
    await expect(page.getByTestId('skill-toggle')).not.toBeChecked()
    await expect(page.locator('[data-testid="mcp-server"][data-name="notes"]')).toBeVisible()
    // A skill is deleted only on the second press; Cancel leaves it be.
    await page.getByTestId('skill-delete').click()
    await expect(page.getByTestId('skill-confirm')).toContainText('Delete deploy?')
    await page.getByTestId('skill-delete-cancel').click()
    await expect(page.getByTestId('skill-confirm')).toHaveCount(0)
    expect(rpc<unknown[]>('skill.list', { bot_id: atlas.id })).toHaveLength(1)
    await page.getByTestId('skill-delete').click()
    await page.getByTestId('skill-delete-confirm').click()
    await expect(page.getByTestId('skills-empty')).toBeVisible()
    await expect.poll(() => rpc<unknown[]>('skill.list', { bot_id: atlas.id })).toEqual([])
    expect(rpc<{ settings: { skills_off: string[] } }>('bot.get', { id: atlas.id }).settings.skills_off).toEqual([])
    await section('routines')
    await expect(page.locator('[data-testid="settings-routine"][data-name="Morning"]')).toBeVisible()
    await section('vault')
    await expect(page.locator('[data-testid="vault-allow"][data-entry="Echo key"]')).toBeChecked()
    await section('approvals')
    await expect(page.locator('[data-mode="never"]')).toHaveAttribute('aria-checked', 'true')
    await expect(page.locator('[data-testid="approval-rule"][data-tool="Bash"]')).toHaveAttribute('data-rule', 'block')
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await page.getByTestId('tab-settings').click()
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
