import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, realpathSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, say, shot } from './helpers'

test('a project manager starts a worker and its terminal streams to the app', async () => {
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-repo-')))
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# demo\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')

  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()

    await say(page, 'Start a worker to add release notes')
    const card = page.locator('[data-block="worker"]')
    await expect(card).toContainText('add release notes')
    await expect(card).toContainText('bosun/add-release-notes')

    // Terminals are off screen until asked for. With the panel open its Workers list leads to
    // them and the header chip stays away; with the panel closed the chip is the way in.
    await expect(page.getByTestId('terminal-mode')).toHaveCount(0)
    await expect(page.getByTestId('worker-row')).toHaveText('add release notes')
    await expect(page.getByTestId('overview-worker')).toHaveCount(1)
    await expect(page.getByTestId('workers-chip')).toHaveCount(0)
    await page.keyboard.press('Meta+Period')
    await expect(page.getByTestId('panel')).toHaveCount(0)
    // The chip opens the panel on the worker's terminal.
    await page.getByTestId('workers-chip').click()
    await expect(page.getByTestId('panel')).toHaveAttribute('data-mode', 'terminal')
    const terminal = page.getByTestId('terminal')
    await expect(terminal).toHaveAttribute('data-state', 'live')
    const screen = (): Promise<string> =>
      terminal.evaluate((el) => {
        const term = (el as unknown as { term: { rows: number; buffer: { active: { getLine: (y: number) => { translateToString: (trim: boolean) => string } | undefined } } } }).term
        return Array.from({ length: term.rows }, (_, y) => term.buffer.active.getLine(y)?.translateToString(true) ?? '').join('\n')
      })
    await expect.poll(screen).toContain('Working on: add release notes')
    await page.waitForTimeout(150)
    expect((await screen()).split('\n')[0]).toBe('Working on: add release notes')
    await shot(page, 'm4-terminal.png')

    // The worker finishes: card, sidebar and chat all say so, and the work is in the worktree.
    await expect(card).toHaveAttribute('data-status', 'done')
    await expect(page.getByTestId('worker-row')).toHaveCount(0)
    await expect(page.getByTestId('messages')).toContainText('The worker finished')
    expect(git('worktree', 'list')).toContain('add-release-notes')
    await shot(page, 'm4-worker-done.png')

    // Removing asks first: the worktree and anything left in it go.
    await page.getByTestId('worker-remove').click()
    await expect(page.getByTestId('worker-remove')).toHaveText('Remove its worktree and branch?')
    expect(git('worktree', 'list')).toContain('add-release-notes')
    await page.getByTestId('worker-remove').click()
    await expect.poll(() => { try { return git('worktree', 'list') } catch { return 'busy: add-release-notes' } }).not.toContain('add-release-notes')
  } finally {
    await t.close()
  }
})

test('a worker that needs the owner asks with cards in the chat, and its manager shows it', async () => {
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-repo-')))
  const git = (...args: string[]): string => execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8' })
  git('init', '-q', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# demo\n')
  git('add', '-A')
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-q', '-m', 'first')

  const t = await launch()
  const { page, rpc } = t
  try {
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    const row = page.locator('[data-testid="project-row"][data-project="Harbor"]')
    await row.click()
    // The worker wants to run a command, then has a question.
    const start = { name: 'Paint', task: 'paint [[permission:Bash npm run build]] [[ask:Which red?|Crimson|Scarlet]] [[sleep:60000]]' }
    await say(page, `[[do:worker_start ${JSON.stringify(start)}]]`)

    // The request is a card at the end of the chat: what it wants, and the exact command.
    const ask = page.locator('[data-block="approval"]')
    await expect(ask).toContainText('Worker Paint wants to run a command')
    await expect(ask).toContainText('npm run build')
    expect(await page.getByTestId('messages').locator('[data-block]').last().getAttribute('data-block')).toBe('approval')
    // The manager shows it needs the owner: its face, its line in the sidebar, the chat's header.
    await expect(row).toContainText('Worker Paint wants to run a command')
    await expect(row.locator('svg[data-state]')).toHaveAttribute('data-state', 'confused')
    await expect(page.getByTestId('bot-status')).toHaveText('Needs you')
    const worker = page.locator('[data-block="worker"]')
    await expect(worker).toHaveAttribute('data-status', 'waiting')
    await expect(worker).toContainText('Asks: wants to run a command')
    await shot(page, 'worker-asks.png')

    // Answered in the chat. The worker goes on to its question, which is a card too.
    // One request never becomes a rule: allow or deny, nothing "always".
    await expect(ask.getByRole('button')).toHaveText(['Allow', 'Deny'])
    await ask.getByRole('button', { name: 'Allow' }).click()
    await expect(ask).toContainText('Allowed')
    const question = page.locator('[data-block="decision"]')
    await expect(question).toContainText('Worker Paint asks: Which red?')
    await expect(question).toContainText('Scarlet: Pick Scarlet')
    await shot(page, 'worker-question.png')
    await question.getByRole('button', { name: 'Scarlet' }).click()
    await expect(question).toHaveAttribute('data-answered', 'true')

    // Nothing waits any more, and the worker heard both answers.
    await expect(worker).toHaveAttribute('data-status', 'working')
    await expect(row).not.toContainText('Needs you')
    await expect(row).not.toContainText('wants to run')
    await expect(page.getByTestId('bot-status')).toHaveCount(0)
    const paint = rpc<{ id: string }[]>('worker.list', {})[0]
    await expect.poll(() => String(rpc('worker.read', { id: paint.id }))).toContain('Permission Bash: allow')
    await expect.poll(() => String(rpc('worker.read', { id: paint.id }))).toContain('Answer: Scarlet')
  } finally {
    await t.close()
  }
})
