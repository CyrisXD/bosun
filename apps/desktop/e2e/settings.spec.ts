import { type Locator, type Page, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, openSection, shot } from './helpers'

/** The same screen in both themes. */
async function themed(page: Page, name: string): Promise<void> {
  for (const theme of ['dark', 'light']) {
    await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme)
    // Colours and the open tab's bar ease over 150 ms.
    await page.waitForTimeout(300)
    await shot(page, `${name}-${theme}.png`)
  }
  await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'))
}

/** Whether a tab of the strip is wholly inside the strip's visible part. */
async function inView(strip: Locator, tab: Locator): Promise<boolean> {
  const a = (await strip.boundingBox())!
  const b = (await tab.boundingBox())!
  return b.x >= a.x - 0.5 && b.x + b.width <= a.x + a.width + 0.5
}

test('settings: the section strip of a narrow panel, the list of a wide one, and the pages', async () => {
  test.setTimeout(90_000)
  const repo = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-settings-')))
  execFileSync('git', ['init', '-q', '-b', 'main'], { cwd: repo })
  writeFileSync(join(repo, 'README.md'), '# harbor\n')
  const t = await launch()
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    const atlas = rpc<{ id: string }>('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    const deploy = rpc<{ id: string }>('library.skill.write', { name: 'deploy', text: '---\nname: deploy\ndescription: Ship a release: tag, build, upload, announce.\n---\n\n# Deploy\n' })
    rpc('library.skill.write', { name: 'triage', text: '---\nname: triage\ndescription: Sort new issues by how much they hurt.\n---\n\n# Triage\n' })
    rpc('library.toggle', { id: deploy.id, bot_id: atlas.id, on: true })
    rpc('vault.add', { kind: 'api_key', name: 'Echo key', origin: 'http://127.0.0.1:9', secret: 'fake-secret' })
    rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })

    await page.locator('[data-testid="bot-row"][data-bot="Atlas"]').click()
    await page.getByTestId('tab-settings').click()
    const strip = page.getByTestId('settings-picker')

    // Narrow: a strip of tabs, not a dropdown. It scrolls sideways and keeps the open tab in view.
    await expect(strip).toBeVisible()
    await expect(page.getByTestId('settings-nav')).toBeHidden()
    expect(await strip.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true)
    await openSection(page, 'skills')
    await expect(strip.locator('[aria-current="page"]')).toHaveAttribute('data-section', 'skills')
    await expect(page.getByTestId('bot-library-item')).toHaveCount(1)
    await expect(page.locator('[data-testid="bot-library-item"][data-name="deploy"] [data-testid="bot-library-toggle"]')).toBeChecked()
    await themed(page, 'settings-narrow-skills')
    await openSection(page, 'danger')
    await expect.poll(() => inView(strip, strip.locator('[data-section="danger"]'))).toBe(true)
    // Arrow keys step through the tabs, as in any tab strip.
    await strip.locator('[data-section="danger"]').focus()
    await page.keyboard.press('ArrowLeft')
    await expect(strip.locator('[aria-current="page"]')).toHaveAttribute('data-section', 'budget')
    await expect(strip.locator('[data-section="budget"]')).toBeFocused()
    await openSection(page, 'profile')
    await expect.poll(() => inView(strip, strip.locator('[data-section="profile"]'))).toBe(true)
    await themed(page, 'settings-narrow-profile')
    await openSection(page, 'approvals')
    await themed(page, 'settings-narrow-approvals')

    // Wide: the same sections as a list beside the page, with icons and a title over the page.
    const resize = page.getByTestId('panel-resize')
    for (let i = 0; i < 12; i++) await resize.press('ArrowLeft')
    await expect(strip).toBeHidden()
    await expect(page.getByTestId('settings-nav')).toBeVisible()
    await openSection(page, 'skills')
    await expect(page.getByTestId('settings-title')).toHaveText('Skills and tools')
    await themed(page, 'settings-wide-skills')
    await openSection(page, 'agent')
    await themed(page, 'settings-wide-agent')
    await openSection(page, 'memory')
    await themed(page, 'settings-wide-memory')

    // A project: the project first, then its manager.
    await page.locator('[data-testid="project-row"][data-project="Harbor"]').click()
    await page.getByTestId('tab-settings').click()
    await openSection(page, 'project')
    await expect(page.getByTestId('project-settings')).toBeVisible()
    await themed(page, 'settings-project')

    // The app's own Settings: one title per page, the same rows and switches.
    await page.getByTestId('open-settings').click()
    await expect(page.getByTestId('app-settings-title')).toHaveText('General')
    await expect(page.getByTestId('show-tools')).toHaveClass(/switch/)
    await themed(page, 'settings-app-general')
    for (const tab of ['hosts', 'vault', 'accounts']) {
      await page.locator(`[data-settings-tab="${tab}"]`).click()
      await expect(page.getByTestId('settings')).toHaveAttribute('data-tab', tab)
      await themed(page, `settings-app-${tab}`)
    }
  } finally {
    await t.close()
    rmSync(repo, { recursive: true, force: true })
  }
})

test('settings: signing in to a second Claude account takes one click', async () => {
  test.setTimeout(60_000)
  const own = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-own-')))
  const fake = join(import.meta.dirname, '../../../target/debug/bosun-fake-harness')
  // The owner is already signed in to Claude Code outside Bosun.
  mkdirSync(join(own, 'claude'), { recursive: true })
  writeFileSync(join(own, 'claude/.fake-login'), 'owner@example.com\nmax\n')
  const t = await launch({
    BOSUN_CLAUDE: fake,
    // The owner's own setup, never the real one.
    CLAUDE_CONFIG_DIR: join(own, 'claude'),
    CODEX_HOME: join(own, 'codex'),
    // The fake "browser" finishes the sign-in after a moment.
    FAKE_SIGNIN_WAIT_MS: '2500',
  })
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    rpc('bot.create', { name: 'Atlas', colour: '#44e3ff', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="accounts"]').click()
    // The owner's own sign-in is shown as the Default account, so adding it again makes sense.
    const ownRow = page.getByTestId('account-default')
    await expect(ownRow).toHaveCount(1)
    await expect(ownRow).toContainText('owner@example.com (Max)')
    await expect(ownRow).toContainText('Claude Code · used by bots with no account')
    await page.getByTestId('account-signin-claude').click()
    const row = page.getByTestId('account-signin')
    await expect(row).toHaveAttribute('data-state', 'waiting')
    await expect(row).toContainText('Finish signing in in your browser.')
    await expect(page.getByTestId('account-signin-copy')).toBeVisible()
    await themed(page, 'accounts-signin-waiting')
    await expect(row).toHaveAttribute('data-state', 'done', { timeout: 15_000 })
    await expect(page.getByTestId('account-signin-result')).toContainText('Added second@example.com (Max)')
    const account = page.getByTestId('account-row')
    await expect(account).toHaveCount(1)
    await expect(account).toContainText('second@example.com (Max)')
    await expect(account).toContainText('Claude Code · Max plan')
    await themed(page, 'accounts-signin-done')
    await page.getByTestId('account-signin-dismiss').click()
    await expect(row).toHaveCount(0)
  } finally {
    await t.close()
    rmSync(own, { recursive: true, force: true })
  }
})

test('settings: image generation installs with one click and goes to a bot', async () => {
  test.setTimeout(60_000)
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-tools-')))
  const bin = join(dir, 'bin')
  const repo = '$HF_HUB_CACHE/models--black-forest-labs--FLUX.2-klein-4B'
  // A fake mflux: the "model" arrives in four sparse pieces, a second apart, then the image.
  const zrepo = '$HF_HUB_CACHE/models--Tongyi-MAI--Z-Image-Turbo'
  const mflux = `#!/bin/sh
case " $* " in *" -m z-image-turbo "*)
  s="${zrepo}/snapshots/abc"; mkdir -p "${zrepo}/blobs" "$s/transformer" "$s/text_encoder" "$s/vae" "$s/tokenizer"
  dd if=/dev/zero of="${zrepo}/blobs/b1" bs=1 count=0 seek=9000000000 2>/dev/null; sleep 1
  for f in transformer/diffusion_pytorch_model.safetensors.index.json transformer/diffusion_pytorch_model-00003-of-00003.safetensors text_encoder/model.safetensors.index.json text_encoder/model-00003-of-00003.safetensors vae/diffusion_pytorch_model.safetensors tokenizer/tokenizer.json; do echo x > "$s/$f"; done
  out=""; while [ $# -gt 0 ]; do [ "$1" = "--output" ] && out="$2"; shift; done; echo png > "$out"; exit 0 ;;
esac
mkdir -p "${repo}/blobs"
for i in 1 2 3 4; do dd if=/dev/zero of="${repo}/blobs/b$i" bs=1 count=0 seek=4000000000 2>/dev/null; sleep 1; done
s="${repo}/snapshots/abc"; mkdir -p "$s/transformer" "$s/text_encoder" "$s/vae" "$s/tokenizer"
for f in transformer/diffusion_pytorch_model.safetensors text_encoder/model.safetensors.index.json text_encoder/model-00001-of-00002.safetensors text_encoder/model-00002-of-00002.safetensors vae/diffusion_pytorch_model.safetensors tokenizer/tokenizer.json; do echo x > "$s/$f"; done
out=""; while [ $# -gt 0 ]; do [ "$1" = "--output" ] && out="$2"; shift; done; echo png > "$out"
`
  writeFileSync(join(dir, 'mflux'), mflux)
  writeFileSync(
    join(dir, 'uv'),
    `#!/bin/sh
case "$1 $2" in
  "tool dir") echo "${bin}" ;;
  "tool list") [ -f "${bin}/mflux-generate-flux2" ] && echo "mflux v0.19.0" ;;
  "tool install") mkdir -p "${bin}"; for p in mflux-generate-flux2 mflux-generate-z-image-turbo; do cp "${dir}/mflux" "${bin}/$p"; chmod +x "${bin}/$p"; done ;;
  "tool uninstall") rm -f "${bin}"/mflux-* ;;
esac
`,
  )
  chmodSync(join(dir, 'uv'), 0o755)
  const t = await launch({ BOSUN_UV: join(dir, 'uv'), HF_HUB_CACHE: join(dir, 'hub') })
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 860))
    const bot = rpc<{ id: string }>('bot.create', { name: 'Concept Artist', colour: '#f59e0b', kind: 'personal' })
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="tools"]').click()
    const tool = page.locator('[data-testid="local-tool"][data-tool="images"]')
    await expect(tool).toHaveAttribute('data-state', 'missing')
    await expect(tool).toContainText('FLUX.2 Klein 4B with mflux · downloads about 16 GB')
    await themed(page, 'local-tools-missing')

    await page.getByTestId('local-tool-install').click()
    await expect(page.getByTestId('local-tool-progress')).toContainText('Downloading FLUX.2 Klein 4B')
    await expect(page.getByTestId('local-tool-progress')).toContainText(/[1-9]\d* GB of 16 GB/)
    await themed(page, 'local-tools-downloading')
    await expect(tool).toHaveAttribute('data-state', 'ready', { timeout: 20_000 })
    await expect(tool).toContainText('Installed · FLUX.2 Klein 4B · mflux 0.19.0')

    const row = page.locator(`[data-testid="local-tool-bot"][data-bot="${bot.id}"]`)
    await row.locator('input').check()
    const onFor = (): string[] => rpc<{ items: { item: { id: string }; on: boolean }[] }>('bot.library', { bot_id: bot.id }).items.filter((i) => i.on).map((i) => i.item.id)
    await expect.poll(onFor).toContain('tool:images')
    await expect(row.locator('input')).toBeChecked()
    await themed(page, 'local-tools-ready')

    // A second model: download it, and bots use it; then back to Klein and delete it.
    const klein = page.locator('[data-testid="local-model"][data-model="flux2-klein-4b"]')
    const zimage = page.locator('[data-testid="local-model"][data-model="z-image-turbo"]')
    await expect(klein).toHaveAttribute('data-selected', 'true')
    await expect(zimage).toContainText('Downloads 33 GB · Apache 2.0, free to use')
    await zimage.getByTestId('local-model-download').click()
    await expect(zimage).toHaveAttribute('data-selected', 'true', { timeout: 20_000 })
    await expect(zimage).toContainText('In use')
    await expect.poll(() => rpc<{ text: string }>('library.get', { id: 'tool:images' }).text).toContain('-m z-image-turbo')
    await themed(page, 'local-tools-models')
    await klein.getByTestId('local-model-use').click()
    await expect(klein).toHaveAttribute('data-selected', 'true')
    await zimage.getByTestId('local-model-delete').click()
    await zimage.getByTestId('local-model-delete-confirm').click()
    await expect(zimage).toHaveAttribute('data-ready', 'false')
    await expect(zimage.getByTestId('local-model-download')).toBeVisible()
  } finally {
    await t.close()
    rmSync(dir, { recursive: true, force: true })
  }
})
