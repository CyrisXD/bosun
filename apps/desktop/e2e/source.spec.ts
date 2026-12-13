import { expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, say, shot } from './helpers'

/** Run git in a folder, at a time some hours ago (so the history has a known order). */
function gitIn(dir: string, hoursAgo = 0): (...args: string[]) => string {
  return (...args) => {
    const date = new Date(Date.now() - hoursAgo * 3_600_000).toISOString()
    return execFileSync('git', ['-C', dir, ...args], { encoding: 'utf8', env: { ...process.env, GIT_AUTHOR_DATE: date, GIT_COMMITTER_DATE: date } }).trim()
  }
}

const APP_TS = `export function greet(name: string): string {
  const greeting = 'Hello'
  return \`\${greeting}, \${name}\`
}

export function count(items: string[]): number {
  return items.length
}

// Padding so the file has lines far from the change.
${Array.from({ length: 30 }, (_, i) => `export const line${i} = ${i}`).join('\n')}
`

test('source control: the graph, commit details, diffs, and staging and committing through the app', async () => {
  // A temp repo with a merged branch, an unmerged branch, a tag and a second worktree. Its
  // "remote" is a bare repo next to it. Nothing here is a real project.
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-source-'))
  const repo = join(tmp, 'harbor')
  mkdirSync(join(repo, 'src'), { recursive: true })
  const at = (h: number) => gitIn(repo, h)
  at(0)('init', '-q', '-b', 'main')
  at(0)('config', 'user.name', 'Mira Chen')
  at(0)('config', 'user.email', 'mira@example.invalid')
  at(0)('config', 'commit.gpgsign', 'false')
  const commit = (hoursAgo: number, message: string): void => {
    at(hoursAgo)('add', '-A')
    at(hoursAgo)('commit', '-q', '-m', message)
  }
  writeFileSync(join(repo, 'README.md'), '# harbor\n\nA small demo.\n')
  writeFileSync(join(repo, 'src/app.ts'), APP_TS)
  writeFileSync(join(repo, '.gitignore'), '.bosun/\n')
  commit(200, 'Start the project')
  at(0)('switch', '-q', '-c', 'feature/search')
  writeFileSync(join(repo, 'src/search.ts'), 'export function search(q: string): string[] {\n  return [q]\n}\n')
  commit(150, 'Add a search box')
  writeFileSync(join(repo, 'src/search.ts'), 'export function search(q: string): string[] {\n  return q ? [q] : []\n}\n\nexport const INDEX = new Map<string, string>()\n')
  commit(120, 'Index titles')
  at(0)('switch', '-q', 'main')
  writeFileSync(join(repo, 'README.md'), '# harbor\n\nA small demo of Bosun.\n')
  commit(100, 'Tune the readme')
  at(0)('switch', '-q', '-c', 'feature/export')
  writeFileSync(join(repo, 'src/export.ts'), 'export const csv = (rows: string[][]): string => rows.map((r) => r.join(",")).join("\\n")\n')
  commit(30, 'Export as CSV')
  at(0)('switch', '-q', 'main')
  at(72)('merge', '-q', '--no-ff', '-m', 'Merge feature/search\n\nSearch by title, with an index.', 'feature/search')
  at(0)('tag', 'v0.1.0')
  at(0)('worktree', 'add', '-q', '-b', 'fix/typo', join(tmp, 'harbor-fix'))
  writeFileSync(join(tmp, 'harbor-fix', 'README.md'), '# Harbor\n\nA small demo of Bosun.\n')
  gitIn(join(tmp, 'harbor-fix'), 48)('commit', '-q', '-am', 'Fix a typo')
  writeFileSync(join(repo, 'package.json'), '{ "name": "harbor", "version": "0.1.1" }\n')
  commit(40, 'Bump the version')
  execFileSync('git', ['init', '-q', '--bare', '-b', 'main', join(tmp, 'remote.git')])
  at(0)('remote', 'add', 'origin', join(tmp, 'remote.git'))
  // Work not committed yet: one edited file and one new one.
  writeFileSync(join(repo, 'src/app.ts'), APP_TS.replace("const greeting = 'Hello'", "const greeting = 'Ahoy'").replace('export const line24 = 24', 'export const line24 = 240'))
  writeFileSync(join(repo, 'notes.txt'), 'Ship the search box.\n')

  const t = await launch()
  try {
    const { page, rpc } = t
    const added = rpc<{ project: { id: string } }>('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await page.getByTestId('tab-source').click()
    const row = (subject: string) => page.locator('[data-testid="commit-row"]').filter({ hasText: subject })
    const subjects = () => page.getByTestId('commit-subject').allTextContents()
    const change = (path: string, area: string) => page.locator(`[data-testid="change-row"][data-path="${path}"][data-area="${area}"]`)

    // ---- the history as a graph ----
    await expect(page.getByTestId('commit-row')).toHaveCount(8)
    expect(await subjects()).toEqual(['Export as CSV', 'Bump the version', 'Fix a typo', 'Merge feature/search', 'Tune the readme', 'Index titles', 'Add a search box', 'Start the project'])
    await expect(page.getByTestId('history-count')).toHaveText('8 commits')
    // The first lane sits on the panel's 20 px edge, like every other line of text in it.
    const dotEdge = await page.getByTestId('history-rows').evaluate((list) => {
      const dot = list.querySelector('[data-testid="commit-row"][data-lane="0"] circle')!.getBoundingClientRect()
      return Math.round(dot.left + dot.width / 2 - list.getBoundingClientRect().left)
    })
    expect(dotEdge).toBe(20)
    // The merge has a line to each parent; its feature branch runs in its own lane beside main.
    await expect(row('Merge feature/search').locator('[data-line="out"]')).toHaveCount(2)
    const lanes = await page.getByTestId('commit-row').evaluateAll((els) => els.map((e) => Number(e.getAttribute('data-lane'))))
    expect(new Set(lanes).size).toBeGreaterThanOrEqual(3)
    await expect(row('Tune the readme').locator('[data-line="pass"]').first()).toBeAttached()
    // Labels: the branch checked out, a tag, a branch, and a branch that lives in another worktree.
    await expect(row('Bump the version').locator('[data-testid="ref-pill"][data-kind="head"]')).toHaveText('main')
    await expect(row('Merge feature/search').locator('[data-testid="ref-pill"][data-kind="tag"]')).toHaveText('v0.1.0')
    await expect(row('Export as CSV').locator('[data-testid="ref-pill"][data-kind="branch"]')).toHaveText('feature/export')
    await expect(row('Fix a typo').locator('[data-testid="ref-pill"][data-worktree="1"]')).toHaveText('fix/typo')

    // ---- one commit in the right panel ----
    await expect(page.getByTestId('panel')).toHaveAttribute('data-kind', 'source')
    await expect(page.getByTestId('panel-source-empty')).toBeVisible()
    await row('Merge feature/search').click()
    await expect(page.getByTestId('panel-commit-subject')).toHaveText('Merge feature/search')
    await expect(page.getByTestId('panel-commit-body')).toHaveText('Search by title, with an index.')
    await expect(page.getByTestId('panel-commit')).toContainText('Mira Chen')
    const files = page.getByTestId('commit-file')
    await expect(files).toHaveCount(1)
    await expect(files).toContainText('search.ts')
    await expect(files).toContainText('+5 −0')
    await shot(page, 'm13-graph.png')
    // A file of the commit opens its diff; Esc goes back to the history.
    await files.click()
    await expect(page.getByTestId('diff-view')).toHaveAttribute('data-kind', 'commit')
    await expect(page.locator('[data-testid="diff-file"][data-path="src/search.ts"]')).toHaveAttribute('data-status', 'A')
    await expect(page.locator('[data-testid="diff-line"][data-kind="+"]')).toHaveCount(5)
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('diff-view')).toHaveCount(0)

    // ⌘-click a second commit: the diff between the two, with a list of its files.
    await row('Start the project').click({ modifiers: ['ControlOrMeta'] })
    await expect(page.getByTestId('diff-view')).toHaveAttribute('data-kind', 'range')
    await expect(page.getByTestId('panel-compare')).toBeVisible()
    await expect(page.getByTestId('diff-file-link')).toHaveCount(2)
    await expect(page.locator('[data-testid="diff-file"]')).toHaveCount(2)
    await page.getByTestId('diff-close').click()
    await expect(page.getByTestId('commit-row').first()).toBeVisible()

    // ---- changes and the diff viewer ----
    await expect(change('src/app.ts', 'unstaged')).toHaveAttribute('data-letter', 'M')
    await expect(change('notes.txt', 'unstaged')).toHaveAttribute('data-letter', 'A')
    await change('src/app.ts', 'unstaged').locator('button').first().click()
    const view = page.getByTestId('diff-view')
    await expect(view).toHaveAttribute('data-kind', 'worktree')
    await expect(page.getByTestId('diff-totals')).toHaveText('+2 −2')
    await expect(page.locator('[data-testid="diff-line"][data-kind="-"]')).toHaveCount(2)
    // Only the words that changed are marked, and the code has syntax colours.
    await expect(page.locator('[data-testid="diff-line"][data-kind="+"] [data-changed="1"]').first()).toHaveText('Ahoy')
    await expect(page.locator('[data-testid="diff-line"] span[style*="color"]').first()).toBeVisible()
    // Unchanged stretches are folded away, with their size.
    await expect(page.locator('[data-testid="diff-gap"]').last()).toContainText('unchanged lines')
    const shown = await page.getByTestId('diff-line').count()
    await page.getByTestId('diff-whole').click()
    await expect.poll(() => page.getByTestId('diff-line').count()).toBeGreaterThan(shown + 20)
    await page.getByTestId('diff-whole').click()
    await expect(page.getByTestId('diff-line')).toHaveCount(shown)
    // Split needs room: in a narrow panel the diff is unified and the choice is not offered.
    await expect(view).toHaveAttribute('data-wide', 'false')
    await expect(page.getByTestId('diff-split')).toHaveCount(0)
    await shot(page, 'm13-diff-narrow.png')
    const edge = (await page.getByTestId('panel-resize').boundingBox())!
    await page.mouse.move(edge.x + edge.width / 2, edge.y + 300)
    await page.mouse.down()
    await page.mouse.move(edge.x - 600, edge.y + 300, { steps: 4 })
    await page.mouse.up()
    await expect(view).toHaveAttribute('data-wide', 'true')
    // Split: old on the left, new on the right.
    await page.getByTestId('diff-split').click()
    await expect(view).toHaveAttribute('data-mode', 'split')
    await expect(page.locator('[data-testid="diff-row"] [data-side="old"][data-kind="-"]')).toHaveCount(2)
    await expect(page.locator('[data-testid="diff-row"] [data-side="new"][data-kind="+"]')).toHaveCount(2)
    await expect(page.locator('[data-testid="diff-row"] span[style*="color"]').first()).toBeVisible()
    await shot(page, 'm13-diff.png')
    // Narrow again: unified without being asked, and split again when there is room.
    const wideEdge = (await page.getByTestId('panel-resize').boundingBox())!
    await page.mouse.move(wideEdge.x + wideEdge.width / 2, wideEdge.y + 300)
    await page.mouse.down()
    await page.mouse.move(wideEdge.x + 240, wideEdge.y + 300, { steps: 4 })
    await page.mouse.up()
    await expect(view).toHaveAttribute('data-mode', 'unified')
    await page.mouse.move(wideEdge.x + 240, wideEdge.y + 300)
    await page.mouse.down()
    await page.mouse.move(wideEdge.x - 300, wideEdge.y + 300, { steps: 4 })
    await page.mouse.up()
    await expect(view).toHaveAttribute('data-mode', 'split')
    await page.getByTestId('diff-unified').click()
    await expect(view).toHaveAttribute('data-mode', 'unified')
    // A new file is shown whole.
    await change('notes.txt', 'unstaged').locator('button').first().click()
    await expect(page.locator('[data-testid="diff-line"][data-kind="+"]')).toHaveText(['1+Ship the search box.'])

    // ---- stage and commit through the app: the new commit shows up on top by itself ----
    await change('src/app.ts', 'unstaged').hover()
    await change('src/app.ts', 'unstaged').getByTestId('change-stage').click()
    await expect(change('src/app.ts', 'staged')).toBeVisible()
    await expect(change('src/app.ts', 'unstaged')).toHaveCount(0)
    await expect(page.getByTestId('commit')).toBeDisabled()
    await page.getByTestId('commit-message').fill('Greet like a sailor')
    await shot(page, 'm13-changes.png')
    await page.getByTestId('commit').click()
    await expect(page.getByTestId('staged-list')).toHaveCount(0)
    await expect(page.getByTestId('commit-message')).toHaveValue('')
    await page.getByTestId('diff-close').click()
    await expect(page.getByTestId('commit-subject').first()).toHaveText('Greet like a sailor')
    await expect(row('Greet like a sailor').locator('[data-testid="ref-pill"][data-kind="head"]')).toHaveText('main')
    expect(at(0)('log', '-1', '--format=%s')).toBe('Greet like a sailor')
    // Unstage puts a file back.
    await change('notes.txt', 'unstaged').hover()
    await change('notes.txt', 'unstaged').getByTestId('change-stage').click()
    await change('notes.txt', 'staged').hover()
    await change('notes.txt', 'staged').getByTestId('change-unstage').click()
    await expect(change('notes.txt', 'unstaged')).toBeVisible()

    // A commit made outside the app (in a terminal, say) appears live too, and so does an edit.
    at(0)('add', 'notes.txt')
    at(0)('commit', '-q', '-m', 'Add notes from a terminal')
    await expect(page.getByTestId('commit-subject').first()).toHaveText('Add notes from a terminal')
    await expect(page.getByTestId('changes-clean')).toHaveText('No changes.')
    writeFileSync(join(repo, 'README.md'), '# harbor\n\nEdited outside.\n')
    await expect(change('README.md', 'unstaged')).toBeVisible()

    // ---- discard asks first ----
    await change('README.md', 'unstaged').hover()
    await change('README.md', 'unstaged').getByTestId('change-discard').click()
    await expect(change('README.md', 'unstaged')).toContainText('Discard changes to README.md?')
    await page.getByTestId('change-discard-yes').click()
    await expect(page.getByTestId('changes-clean')).toBeVisible()
    expect(readFileSync(join(repo, 'README.md'), 'utf8')).toContain('A small demo of Bosun.')

    // ---- branches and the stash ----
    await page.getByTestId('branch-new').click()
    await page.getByTestId('branch-name').fill('try/idea')
    await page.getByTestId('branch-create').click()
    await expect(page.getByTestId('branch-select')).toHaveValue('try/idea')
    await expect(row('Add notes from a terminal').locator('[data-testid="ref-pill"][data-kind="head"]')).toHaveText('try/idea')
    await page.getByTestId('branch-select').selectOption('main')
    await expect(row('Add notes from a terminal').locator('[data-testid="ref-pill"][data-kind="head"]')).toHaveText('main')
    expect(at(0)('branch', '--show-current')).toBe('main')
    // A name git will not take is refused in git's words, and nothing changes.
    await page.getByTestId('branch-new').click()
    await page.getByTestId('branch-name').fill('bad name')
    await page.getByTestId('branch-create').click()
    await expect(page.getByTestId('source-error')).toContainText('cannot be a branch name')
    await page.getByTestId('branch-new').click()
    writeFileSync(join(repo, 'README.md'), '# harbor\n\nHalf an idea.\n')
    await expect(change('README.md', 'unstaged')).toBeVisible()
    await page.getByTestId('stash-push').click()
    await expect(page.getByTestId('changes-clean')).toBeVisible()
    await expect(page.getByTestId('stash-pop')).toHaveAttribute('data-count', '1')
    await page.getByTestId('stash-pop').click()
    await expect(change('README.md', 'unstaged')).toBeVisible()
    await expect(page.getByTestId('stash-pop')).toHaveAttribute('data-count', '0')

    // ---- filter and search ----
    await page.getByTestId('history-search').fill('search')
    await expect(page.getByTestId('commit-row')).toHaveCount(2)
    expect(await subjects()).toEqual(['Merge feature/search', 'Add a search box'])
    await expect(page.getByTestId('history-count')).toHaveText('2 matches')
    await page.getByTestId('history-search').fill(at(0)('rev-parse', 'v0.1.0').slice(0, 9))
    await expect(page.getByTestId('commit-subject')).toHaveText(['Merge feature/search'])
    await page.getByTestId('history-search').fill('')
    await expect(page.getByTestId('commit-row')).toHaveCount(10)
    await page.getByTestId('history-current').click()
    await expect(page.getByTestId('commit-row')).toHaveCount(8)
    await expect(row('Export as CSV')).toHaveCount(0)
    await page.getByTestId('history-all').click()
    await expect(page.getByTestId('commit-row')).toHaveCount(10)

    // ---- commit and push asks first, and goes to the bare repo in the temp folder ----
    await change('README.md', 'unstaged').hover()
    await change('README.md', 'unstaged').getByTestId('change-stage').click()
    await page.getByTestId('commit-message').fill('Half an idea')
    await page.getByTestId('commit-push').click()
    await expect(page.getByTestId('push-confirm')).toContainText('Commit and push main?')
    await page.getByTestId('push-yes').click()
    await expect(row('Half an idea').locator('[data-testid="ref-pill"][data-kind="remote"]')).toHaveText('origin/main')
    expect(execFileSync('git', ['-C', join(tmp, 'remote.git'), 'rev-parse', 'main'], { encoding: 'utf8' }).trim()).toBe(at(0)('rev-parse', 'HEAD'))

    // ---- a worker's worktree has the same view ----
    await page.getByTestId('tab-overview').click()
    await say(page, '[[do:worker_start {"name":"notes","task":"add notes [[write:a.txt one]] [[commit:add notes]] [[write:c.txt three]] [[sleep:60000]]"}]]')
    const worker = page.getByTestId('overview-worker')
    await expect(worker).toContainText('bosun/notes')
    await expect(worker.getByTestId('overview-worker-diff')).toBeVisible({ timeout: 15_000 })
    await worker.hover()
    await page.getByTestId('overview-review').click()
    await expect(page.getByTestId('source-control')).toHaveAttribute('data-scope', 'worker')
    await expect(page.getByTestId('source-scope')).toContainText('Worker notes')
    await expect(page.getByTestId('branch-name-fixed')).toHaveText('bosun/notes')
    await expect(change('c.txt', 'unstaged')).toHaveAttribute('data-letter', 'A')
    await expect(page.locator('[data-testid="commit-row"] [data-testid="ref-pill"][data-kind="head"]')).toHaveText('bosun/notes')
    await expect(page.locator('[data-testid="commit-row"] [data-testid="ref-pill"][data-kind="head"]')).toHaveAttribute('data-worker', '1')
    await page.getByTestId('source-scope-clear').click()
    await expect(page.getByTestId('source-control')).toHaveAttribute('data-scope', 'project')
    await expect(page.getByTestId('branch-select')).toHaveValue('main')
    await expect(row('add notes').locator('[data-testid="ref-pill"][data-worker="1"]')).toHaveText('bosun/notes')
    // The Overview's worker list and the worker's card in chat open the same view.
    await page.getByTestId('tab-overview').click()
    await page.getByTestId('overview-review').click()
    await expect(page.getByTestId('source-control')).toHaveAttribute('data-scope', 'worker')
    await page.getByTestId('tab-overview').click()
    await page.locator('[data-block="worker"] [data-action="review"]').first().click()
    await expect(page.getByTestId('source-scope')).toContainText('Worker notes')
    void added
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})

test('source control stays quick on a history of 10,000 commits', async () => {
  // A generated repo: a main line where every 25th commit merges a short side branch.
  const tmp = mkdtempSync(join(tmpdir(), 'bosun-e2e-big-'))
  const repo = join(tmp, 'big')
  mkdirSync(repo)
  const git = gitIn(repo)
  git('init', '-q', '-b', 'main')
  const who = 'Test <test@example.invalid>'
  const data = (s: string): string => `data ${Buffer.byteLength(s)}\n${s}\n`
  let stream = ''
  let mark = 0
  let main = 0
  const add = (ref: string, message: string, from: number, merge = 0): number => {
    mark++
    stream += `commit ${ref}\nmark :${mark}\ncommitter ${who} ${1_600_000_000 + mark * 60} +0000\n${data(message)}`
    if (from) stream += `from :${from}\n`
    if (merge) stream += `merge :${merge}\n`
    stream += `M 100644 inline file-${mark % 40}.txt\n${data(`line ${mark}\n`)}`
    return mark
  }
  while (mark < 10_000) {
    if (main && mark % 25 === 0 && mark < 9_990) {
      const side = add('refs/heads/side', `Side work ${mark}`, main)
      const side2 = add('refs/heads/side', `More side work ${mark}`, side)
      main = add('refs/heads/main', `Change ${mark}`, main)
      main = add('refs/heads/main', `Merge side ${mark}`, main, side2)
    } else {
      main = add('refs/heads/main', `Change ${mark}`, main)
    }
  }
  execFileSync('git', ['-C', repo, 'fast-import', '--quiet'], { input: stream, maxBuffer: 1 << 30 })
  git('reset', '-q', '--hard')
  expect(Number(git('rev-list', '--count', '--all'))).toBe(10_000)

  const t = await launch()
  try {
    const { page, rpc } = t
    const added = rpc<{ project: { id: string } }>('project.add', { path: repo, name: 'Big', hello: false })
    await page.locator('[data-testid="project-row"][data-project="Big"]').click()
    // First paint: from the click on the tab to the first row of the history.
    const from = Date.now()
    await page.getByTestId('tab-source').click()
    await page.getByTestId('commit-row').first().waitFor()
    const firstPaintMs = Date.now() - from
    await expect(page.getByTestId('history-count')).toHaveText('10,000 commits')
    // Only the rows on screen are in the page.
    expect(await page.getByTestId('commit-row').count()).toBeLessThan(120)

    // Scroll for two seconds, a screen at a time, and time every frame.
    const frames = await page.evaluate(async () => {
      const el = document.querySelector('[data-testid="history-rows"]') as HTMLElement
      const times: number[] = []
      let last = performance.now()
      const until = last + 2000
      await new Promise<void>((done) => {
        const step = (now: number): void => {
          times.push(now - last)
          last = now
          el.scrollTop += 400
          if (now < until) requestAnimationFrame(step)
          else done()
        }
        requestAnimationFrame(step)
      })
      times.sort((a, b) => a - b)
      return { n: times.length, median: times[Math.floor(times.length / 2)]!, p95: times[Math.floor(times.length * 0.95)]!, max: times[times.length - 1]! }
    })
    // Older pages were fetched on the way down.
    await expect.poll(async () => Number(await page.getByTestId('history').getAttribute('data-count'))).toBeGreaterThan(400)
    // The daemon's side of a page, alone: the first one, and one deep in the history.
    const time = (params: object): number => {
      const start = Date.now()
      rpc('git.log', { project_id: added.project.id, ...params })
      return Date.now() - start
    }
    const pageMs = time({})
    const deepMs = time({ skip: 9000 })
    const line = `M13 perf (10,000 commits): first paint ${firstPaintMs} ms; scroll frames n=${frames.n} median ${frames.median.toFixed(1)} ms, p95 ${frames.p95.toFixed(1)} ms, max ${frames.max.toFixed(1)} ms; git.log first page ${pageMs} ms, page at 9,000 ${deepMs} ms (both include starting the CLI)`
    console.log(line)
    test.info().annotations.push({ type: 'perf', description: line })
    // Measured, not gated; only a sanity bound so a hang fails.
    expect(firstPaintMs).toBeLessThan(15_000)
  } finally {
    await t.close()
    rmSync(tmp, { recursive: true, force: true })
  }
})
