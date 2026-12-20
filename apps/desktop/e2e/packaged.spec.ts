import { type ElectronApplication, _electron as electron, expect, test } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

// The packaged app, as a release ships it: it starts the daemon it carries, shows its version,
// and runs the demo with the agent stand-in it carries. Not part of the usual run:
//   node scripts/package.mjs --dir
//   BOSUN_PACKAGED=release/mac-arm64/Bosun.app/Contents/MacOS/Bosun npx playwright test e2e/packaged.spec.ts
//   (Linux: release/linux-unpacked/bosun-desktop, or linux-arm64-unpacked)
const exe = process.env.BOSUN_PACKAGED
const version = (JSON.parse(readFileSync(join(import.meta.dirname, '../package.json'), 'utf8')) as { version: string }).version

test('the packaged app runs on its own daemon and shows the demo', async () => {
  test.skip(!exe, 'set BOSUN_PACKAGED to the packaged app to run this')
  test.setTimeout(120_000)
  const home = mkdtempSync(join(tmpdir(), 'bosun-packaged-'))
  const env = { ...(process.env as Record<string, string>), BOSUN_E2E: '1', BOSUN_HOME: join(home, 'home'), BOSUN_PORT: '0', BOSUN_VAULT_KEY: 'file', BOSUN_PRICE_URL: 'off', BOSUN_OPEN: 'off', BOSUN_NPM_REGISTRY: 'off', BOSUN_LOCAL_MODELS: 'off' }
  for (const k of ['BOSUN_BIN', 'BOSUN_URL', 'BOSUN_TOKEN', 'BOSUN_DEMO', 'ELECTRON_RENDERER_URL']) delete (env as Record<string, string | undefined>)[k]
  let app: ElectronApplication | undefined
  try {
    app = await electron.launch({ executablePath: exe!, args: [`--user-data-dir=${join(home, 'electron')}`, '--mute-audio', ...(process.platform === 'linux' ? ['--no-sandbox'] : [])], env })
    const page = await app.firstWindow()
    await page.waitForSelector('[data-ready="1"]', { timeout: 60_000 })
    await expect(page.getByTestId('daemon-error')).toHaveCount(0)

    // Its own daemon, of its own version, from inside the package (or, for an AppImage, from the copy in its home).
    const info = JSON.parse(readFileSync(join(home, 'home', 'daemon.json'), 'utf8')) as { pid: number; version: string }
    expect(info.version).toBe(version)
    const command = execFileSync('ps', ['-o', 'command=', '-p', String(info.pid)], { encoding: 'utf8' }).trim()
    expect(command).toMatch(/(Resources|resources|\/bin)\/bosund$/)
    expect(await app.evaluate(({ app }) => app.isPackaged)).toBe(true)

    // The first screen, then Settings: the version, and no update check failing loudly.
    await expect(page.getByTestId('first-run')).toBeVisible()
    // No sidebar on the first screen: the shortcut opens Settings.
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+,' : 'Control+,')
    await page.locator('[data-settings-tab="general"]').click()
    await expect(page.getByTestId('app-version')).toContainText(version)
    await expect(page.getByTestId('update-notice')).toHaveCount(0)

    // Demo mode runs on the stand-in agent the package carries.
    await Promise.all([page.waitForEvent('load'), page.getByTestId('demo-mode').click()])
    await page.waitForSelector('[data-ready="1"]', { timeout: 60_000 })
    await expect(page.getByTestId('daemon-error')).toHaveCount(0)
    await expect(page.getByTestId('section-tile').first()).toBeVisible({ timeout: 30_000 })
    await expect(page.locator('[data-testid="bot-row"]').first()).toBeVisible()
  } finally {
    await app?.close().catch(() => {})
    // The daemon outlives the app by design: stop this test's.
    try {
      process.kill((JSON.parse(readFileSync(join(home, 'home', 'daemon.json'), 'utf8')) as { pid: number }).pid)
    } catch {
      // gone already
    }
    rmSync(home, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 })
  }
})
