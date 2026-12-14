import { expect, test } from '@playwright/test'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ROOT, launch, themedShot } from './helpers'

const BIN = join(ROOT, 'target/debug')
const FAKE = join(ROOT, 'crates/bosund/tests/fixtures/fake-ssh')

/** A port nothing listens on. */
function freePort(): Promise<number> {
  return new Promise((resolve) => {
    const s = createServer()
    s.listen(0, '127.0.0.1', () => {
      const port = (s.address() as { port: number }).port
      s.close(() => resolve(port))
    })
  })
}

function wrapper(path: string, body: string): void {
  writeFileSync(path, body)
  chmodSync(path, 0o755)
}

// The stand-in ssh runs the daemon's real remote scripts in a fake home with stand-in uname,
// launchctl, docker… "mac-mini" is a Mac with this Mac's chip: the install copies this build's real
// bosund and bosun there, the fake launchctl starts that real daemon, and the app pairs with it.
test('add a server over ssh: pick, check, install, pair, its agents, a bot on it, stop and remove', async () => {
  test.setTimeout(120_000)
  const dir = mkdtempSync(join(tmpdir(), 'bosun-e2e-ssh-'))
  const remote = join(dir, 'remote')
  wrapper(join(dir, 'ssh'), `#!/bin/sh\nFAKE_SSH_ROOT='${remote}' exec '${join(FAKE, 'ssh')}' "$@"\n`)
  wrapper(join(dir, 'docker'), `#!/bin/sh\nLOCAL_DOCKER_STATE='${join(dir, 'local-docker')}' exec '${join(FAKE, 'local-docker')}' "$@"\n`)
  writeFileSync(join(dir, 'ssh_config'), 'Host *\n  ServerAliveInterval 30\nHost mac-mini linux-box nodocker-box locked-box hostkey-box\n')
  mkdirSync(remote, { recursive: true })
  const port = await freePort()
  const t = await launch({ BOSUN_SSH: join(dir, 'ssh'), BOSUN_SSH_CONFIG: join(dir, 'ssh_config'), BOSUN_SERVER_BINS: BIN, BOSUN_DOCKER: join(dir, 'docker'), BOSUN_SSH_KEYSCAN: join(FAKE, 'ssh-keyscan'), BOSUN_SSH_KNOWN_HOSTS: join(dir, 'known_hosts') })
  const { page, rpc } = t
  const pidFile = join(remote, 'mac-mini/home/.fake/bosund.pid')
  try {
    rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
    await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await page.getByTestId('server-add').click()
    const box = page.getByTestId('add-server')
    await expect(page.getByTestId('server-choice')).toHaveCount(5)
    await expect(page.getByTestId('server-check')).toBeDisabled()

    // A machine that refuses this Mac's key: what to run, never a password prompt.
    await page.locator('[data-testid="server-choice"][data-target="locked-box"]').click()
    await page.getByTestId('server-check').click()
    await expect(page.getByTestId('server-error')).toContainText('ssh-copy-id locked-box')
    await themedShot(page, 'server-auth-failed')

    // A host key this Mac does not know: its fingerprint, and trusting it adds it and checks again.
    await page.locator('[data-testid="server-choice"][data-target="hostkey-box"]').click()
    await page.getByTestId('server-check').click()
    await expect(page.getByTestId('server-fingerprint')).toHaveText('SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU')
    await expect(page.getByTestId('server-hostkey')).toContainText('ssh_host_ed25519_key.pub')
    await themedShot(page, 'server-hostkey')
    await page.getByTestId('server-trust').click()
    await expect(box).toHaveAttribute('data-stage', 'checked')
    await expect(page.getByTestId('server-found')).toContainText('Usable')
    expect(readFileSync(join(dir, 'known_hosts'), 'utf8')).toMatch(/^hostkey-box ssh-ed25519 AAAA/)
    await page.getByTestId('server-back').click()

    // Linux without Docker: the one command to install it, and no Install button.
    await page.locator('[data-testid="server-choice"][data-target="nodocker-box"]').click()
    await page.getByTestId('server-check').click()
    await expect(box).toHaveAttribute('data-stage', 'checked')
    await expect(page.getByTestId('server-blocker')).toContainText('Install Docker on nodocker-box')
    await expect(page.getByTestId('server-blocker')).toContainText('get.docker.com')
    await expect(page.getByTestId('server-install')).toHaveCount(0)
    await themedShot(page, 'server-no-docker')
    await page.getByTestId('server-back').click()

    // Linux with Docker: the image is built here and streamed over, published on its private address.
    await page.locator('[data-testid="server-choice"][data-target="linux-box"]').click()
    await page.getByTestId('server-check').click()
    await expect(page.getByTestId('server-found')).toContainText('Usable')
    await expect(page.getByTestId('server-address')).toContainText('10.0.0.9:7717 · local network')
    await expect(page.getByTestId('server-plan')).toContainText('Build the bosund image for linux/amd64')
    await expect(page.getByTestId('server-warning')).toContainText('not on Tailscale')
    await themedShot(page, 'server-checked-docker')
    await page.getByTestId('server-back').click()

    // A Mac: typed, on a port of its own.
    await page.getByTestId('server-typed').fill('me@mac-mini')
    await page.getByText('Port and network').click()
    await page.getByTestId('server-port').fill(String(port))
    await themedShot(page, 'server-pick')
    await page.getByTestId('server-check').click()
    await expect(page.getByTestId('server-plan')).toContainText('Start it with launchd')
    await expect(page.getByTestId('server-address')).toContainText(`localhost:${port} · Tailscale`)
    await themedShot(page, 'server-checked-mac')

    // A slow start there: hide the install (it goes on), show it again, cancel it, check again.
    const fake = join(remote, 'mac-mini/home/.fake')
    mkdirSync(fake, { recursive: true })
    writeFileSync(join(fake, 'slow'), '')
    await page.getByTestId('server-install').click()
    await expect(page.locator('[data-testid="server-step"][data-step="start"]')).toHaveAttribute('data-state', 'running', { timeout: 30_000 })
    await themedShot(page, 'server-installing')
    await page.getByTestId('server-hide').click()
    await expect(box).toHaveCount(0)
    await page.getByTestId('server-shown').click()
    await page.getByTestId('server-cancel').click()
    await expect(page.getByTestId('server-error')).toContainText('Cancelled')
    rmSync(join(fake, 'slow'))
    await page.getByTestId('server-retry').click()
    await expect(page.getByTestId('server-plan')).toContainText('Start it with launchd')
    await page.getByTestId('server-install').click()
    await expect(page.getByTestId('server-step').first()).toBeVisible()
    await expect(box).toHaveAttribute('data-stage', 'done', { timeout: 60_000 })

    // Added like a copied link, without one ever on screen: online, with its agents and a bot to make.
    await expect(page.locator('[data-testid="host-row"][data-host="mac-mini"]')).toContainText('Online')
    await expect(page.getByTestId('settings')).not.toContainText('code=')
    await expect(page.getByTestId('agents')).toContainText('On mac-mini')
    await expect(page.getByTestId('server-create-bot')).toHaveText('Create a bot on mac-mini')
    await themedShot(page, 'server-done')
    // The real daemon there listens on loopback and its one picked address, under the fake home.
    const plist = readFileSync(join(remote, 'mac-mini/home/Library/LaunchAgents/org.bosun.server.plist'), 'utf8')
    expect(plist).toContain('<key>BOSUN_BIND</key><string>127.0.0.1</string>')
    expect(existsSync(pidFile)).toBe(true)

    await page.getByTestId('server-create-bot').click()
    await page.getByTestId('create-bot-kind').getByRole('button', { name: /Personal/ }).click()
    await expect(page.getByTestId('bot-host')).toHaveValue(/^h_/)
    await expect(page.getByTestId('bot-host').locator('option:checked')).toHaveText(/mac-mini/i)
    await page.keyboard.press('Escape')

    // Stop and remove: asks first, keeps its data unless the box is ticked.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()
    await page.getByTestId('host-server-remove').click()
    await expect(page.getByTestId('host-server-confirm')).toContainText('Stop Bosun on me@mac-mini')
    await expect(page.getByTestId('host-server-forget')).toHaveCount(0)
    await themedShot(page, 'server-remove')
    // Its daemon gone: "Forget without contacting" is offered too (stopping still works over SSH).
    process.kill(Number(readFileSync(pidFile, 'utf8').trim()))
    await expect(page.locator('[data-testid="host-row"][data-host="mac-mini"]')).not.toHaveAttribute('data-state', 'open', { timeout: 20_000 })
    await expect(page.getByTestId('host-server-forget')).toBeVisible()
    await page.getByTestId('host-server-stop').click()
    await expect(page.locator('[data-testid="host-row"][data-host="mac-mini"]')).toHaveCount(0)
    await expect(page.getByTestId('host-row')).toHaveCount(1)
    expect(existsSync(pidFile)).toBe(false)
    expect(existsSync(join(remote, 'mac-mini/home/.bosun-server/data'))).toBe(true)
    expect(existsSync(join(remote, 'mac-mini/home/Library/LaunchAgents/org.bosun.server.plist'))).toBe(false)
  } finally {
    if (existsSync(pidFile)) {
      try {
        process.kill(Number(readFileSync(pidFile, 'utf8').trim()))
      } catch {}
    }
    await t.close()
    rmSync(dir, { recursive: true, force: true })
  }
})
