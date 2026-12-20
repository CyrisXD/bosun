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
// launchctl, docker… The owner's case: the alias `m1` reaches the Mac "mac-pro" as m1pro (its own
// key), and mac-pro is on the tailnet too (fixtures/fake-ssh/local-net). mac-pro only lets m1pro
// in. It is a Mac with this computer's chip: the install copies this build's real bosund and bosun
// there, the fake launchctl starts that real daemon, and the app pairs with it.
async function setup() {
  const dir = mkdtempSync(join(tmpdir(), 'bosun-e2e-ssh-'))
  const remote = join(dir, 'remote')
  wrapper(join(dir, 'ssh'), `#!/bin/sh\nFAKE_SSH_ROOT='${remote}' exec '${join(FAKE, 'ssh')}' "$@"\n`)
  wrapper(join(dir, 'docker'), `#!/bin/sh\nLOCAL_DOCKER_STATE='${join(dir, 'local-docker')}' exec '${join(FAKE, 'local-docker')}' "$@"\n`)
  writeFileSync(join(dir, 'ssh_config'), 'Host m1\n  HostName mac-pro\n  User m1pro\n  IdentityFile ~/.ssh/id_ed25519\nHost linux-box hostkey-box\nHost *\n  ServerAliveInterval 30\n')
  mkdirSync(join(remote, 'mac-pro/home/.fake'), { recursive: true })
  writeFileSync(join(remote, 'mac-pro/users'), 'm1pro\n')
  writeFileSync(join(remote, 'mac-pro/home/.fake/claude-signed-in'), '')
  const port = await freePort()
  const t = await launch({
    BOSUN_SSH: join(dir, 'ssh'),
    BOSUN_SSH_CONFIG: join(dir, 'ssh_config'),
    BOSUN_SERVER_BINS: BIN,
    BOSUN_DOCKER: join(dir, 'docker'),
    BOSUN_SSH_KEYSCAN: join(FAKE, 'ssh-keyscan'),
    BOSUN_SSH_KNOWN_HOSTS: join(dir, 'known_hosts'),
    BOSUN_NET_BIN: join(FAKE, 'local-net'),
  })
  const { page } = t
  const pidFile = join(remote, 'mac-pro/home/.fake/bosund.pid')
  return {
    dir,
    remote,
    port,
    t,
    page,
    rpc: t.rpc,
    pidFile,
    box: page.getByTestId('add-server'),
    choice: (target: string) => page.locator(`[data-testid="server-choice"][data-target="${target}"]`),
    method: (id: string) => page.locator(`[data-testid="server-method"][data-method="${id}"]`),
    /** Settings › Hosts, with a bot so the app is past its first run. */
    open: async () => {
      t.rpc('bot.create', { name: 'Ada', colour: '#44e3ff', kind: 'personal' })
      await expect(page.locator('[data-testid="bot-row"][data-bot="Ada"]')).toBeVisible()
      await page.getByTestId('open-settings').click()
      await page.locator('[data-settings-tab="hosts"]').click()
    },
    cleanup: async () => {
      if (existsSync(pidFile)) {
        try {
          process.kill(Number(readFileSync(pidFile, 'utf8').trim()))
        } catch {}
      }
      await t.close()
      rmSync(dir, { recursive: true, force: true })
    },
  }
}

test('add a server: the whole wizard, a refused key recovered through the alias, going back; a Linux box; an unknown host key', async () => {
  test.setTimeout(120_000)
  const s = await setup()
  const { page, box, choice, method, port, dir } = s
  try {
    await s.open()
    await page.getByTestId('server-add').click()

    // 1. Machine: one row a machine. m1 and the Tailscale peer mac-pro are one row with the alias
    // as target; online first, the offline peer last and dimmed; the phone is not offered.
    // A script written just now can take seconds to start the first time on macOS.
    await expect(page.getByTestId('server-choice')).toHaveCount(4, { timeout: 20_000 })
    await expect(page.getByTestId('server-choice').first()).toHaveAttribute('data-target', 'm1')
    await expect(choice('m1')).toContainText('mac-pro · Tailscale · macOS · m1pro@')
    await expect(choice('nas.tail.ts.net')).toContainText('Offline · last seen')
    await expect(page.getByTestId('server-choice').last()).toHaveAttribute('data-target', 'nas.tail.ts.net')
    await expect(page.getByTestId('server-connect')).toBeDisabled()
    await choice('m1').click()
    await expect(page.locator('[data-testid="server-step-tab"][data-step="machine"]')).toHaveAttribute('data-state', 'current')
    await themedShot(page, 'server-wizard-machine')

    // 2. Connect, typed as its Tailscale name: ssh goes as this computer's user and is refused. In
    // place: the alias that reaches it, another user, and the ssh-copy-id command.
    await page.getByTestId('server-typed').fill('mac-pro.tail.ts.net')
    await page.getByTestId('server-connect').click()
    await expect(page.getByTestId('server-refused')).toContainText('did not accept this computer\'s SSH key for me')
    await expect(page.getByTestId('server-use-alias')).toHaveAttribute('data-alias', 'm1')
    await expect(page.getByTestId('server-copy-id')).toHaveText('ssh-copy-id mac-pro.tail.ts.net')
    await expect(page.getByTestId('server-next')).toHaveCount(0)
    await themedShot(page, 'server-wizard-refused')
    // Another user that is refused too comes back to the same help.
    await page.getByTestId('server-other-user').fill('guest')
    await page.getByTestId('server-as-user').click()
    await expect(page.getByTestId('server-refused')).toContainText('for guest')
    await page.getByTestId('server-use-alias').click()
    await expect(page.getByTestId('server-connected')).toContainText('Connected as m1pro to mac-pro')
    await expect(page.getByTestId('server-docker')).toHaveText(/not used on macOS$/i)
    await expect(page.getByTestId('server-found')).toContainText('macOS 26.1')
    await expect(page.getByTestId('server-already')).toHaveText('Not installed')
    // Its login shell finds Claude Code, signed in.
    await expect(page.locator('[data-testid="server-agent"][data-harness="claude"]')).toContainText('2.1.3')
    await expect(page.locator('[data-testid="server-agent"][data-harness="claude"]')).toContainText('signed in')
    await expect(page.getByTestId("server-agent-signin")).toHaveAttribute("data-state", "in")
    await themedShot(page, 'server-wizard-connected')

    // 3. How it runs: a Mac's two ways, the background service recommended. Pick the other,
    // go back and forward again: the choice stays.
    await page.getByTestId('server-next').click()
    await expect(page.getByTestId('server-method')).toHaveCount(2)
    await expect(page.getByTestId('server-method').first()).toHaveAttribute('data-method', 'launchd')
    await expect(method('launchd')).toHaveAttribute('aria-checked', 'true')
    await expect(method('launchd')).toContainText('Recommended')
    await method('nohup').click()
    await page.getByTestId('server-back').click()
    await expect(box).toHaveAttribute('data-stage', 'connect')
    await expect(page.getByTestId('server-connected')).toBeVisible()
    await page.getByTestId('server-next').click()
    await expect(method('nohup')).toHaveAttribute('aria-checked', 'true')
    await method('launchd').click()
    // Network: Tailscale (recommended) or local network (not there), and the port.
    await expect(page.locator('[data-testid="server-network"][data-network="tailscale"] input')).toBeChecked()
    await expect(page.locator('[data-testid="server-network"][data-network="lan"] input')).toBeDisabled()
    await page.getByTestId('server-port').fill(String(port))
    await themedShot(page, 'server-wizard-method')

    // 4. Review: the exact steps, where files go, how to remove it. Back keeps the port.
    await page.getByTestId('server-next').click()
    await expect(page.getByTestId('server-plan')).toContainText('Start it with launchd')
    await expect(page.getByTestId('server-plan')).toContainText(`Listen for this app on localhost, port ${port}`)
    await expect(page.getByTestId('server-files')).toContainText('~/Library/LaunchAgents/org.bosun.server.plist')
    await expect(page.getByTestId('server-remove-hint')).toContainText('bosun server remove m1')
    await themedShot(page, 'server-wizard-review')
    await page.locator('[data-testid="server-step-tab"][data-step="method"]').click()
    await expect(page.getByTestId('server-port')).toHaveValue(String(port))
    await page.getByTestId('server-next').click()
    await expect(page.getByTestId('server-install')).toBeEnabled()

    await page.getByTestId('server-cancel-flow').click()

    // A Linux machine with Docker: its cards, the ones not possible here saying why.
    await page.getByTestId('server-add').click()
    await choice('linux-box').click()
    await page.getByTestId('server-connect').click()
    await expect(page.getByTestId('server-found')).toContainText('Usable')
    await expect(page.getByTestId('server-agents')).toContainText('None found')
    await page.getByTestId('server-next').click()
    await expect(method('docker')).toHaveAttribute('aria-checked', 'true')
    await expect(method('systemd')).toHaveAttribute('data-available', 'false')
    await expect(method('systemd')).toContainText('no systemd')
    await expect(page.locator('[data-testid="server-network"][data-network="lan"] input')).toBeChecked()
    await themedShot(page, 'server-wizard-method-linux')
    await page.getByTestId('server-back').click()
    await page.getByTestId('server-back').click()

    // An unknown host key: its fingerprint on Connect; trusting it checks again.
    await page.getByTestId('server-typed').fill('hostkey-box')
    await page.getByTestId('server-connect').click()
    await expect(page.getByTestId('server-fingerprint')).toHaveText('SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU')
    await themedShot(page, 'server-wizard-hostkey')
    await page.getByTestId('server-trust').click()
    await expect(page.getByTestId('server-connected')).toBeVisible()
    expect(readFileSync(join(dir, 'known_hosts'), 'utf8')).toMatch(/^hostkey-box ssh-ed25519 AAAA/)
    await page.getByTestId('server-cancel-flow').click()
  } finally {
    await s.cleanup()
  }
})

test('add a server: install (hidden, cancelled, again), paired, an agent on it, checked again, removed', async () => {
  test.setTimeout(120_000)
  const s = await setup()
  const { page, box, choice, method, port, remote, pidFile } = s
  try {
    await s.open()
    // Straight through to Review: m1, connect, launchd on the port.
    await page.getByTestId('server-add').click()
    // A script written just now can take seconds to start the first time on macOS.
    await choice('m1').click({ timeout: 20_000 })
    await page.getByTestId('server-connect').click()
    await expect(page.getByTestId('server-connected')).toContainText('Connected as m1pro to mac-pro', { timeout: 20_000 })
    await page.getByTestId('server-next').click()
    await expect(method('launchd')).toHaveAttribute('aria-checked', 'true')
    await page.getByTestId('server-port').fill(String(port))
    await page.getByTestId('server-next').click()
    await expect(page.getByTestId('server-install')).toBeEnabled()

    // 5. Install. A slow start there: hide it (it goes on), show it, cancel, check again.
    const fake = join(remote, 'mac-pro/home/.fake')
    writeFileSync(join(fake, 'slow'), '')
    await page.getByTestId('server-install').click()
    await expect(page.locator('[data-testid="server-step"][data-step="start"]')).toHaveAttribute('data-state', 'running', { timeout: 30_000 })
    await themedShot(page, 'server-wizard-installing')
    await page.getByTestId('server-hide').click()
    await expect(box).toHaveCount(0)
    await page.getByTestId('server-shown').click()
    await page.getByTestId('server-cancel').click()
    await expect(page.getByTestId('server-error')).toContainText('Cancelled')
    rmSync(join(fake, 'slow'))
    await page.getByTestId('server-retry').click()
    await expect(page.getByTestId('server-connected')).toBeVisible()
    await page.getByTestId('server-next').click()
    await expect(method('launchd')).toHaveAttribute('aria-checked', 'true')
    await page.getByTestId('server-next').click()
    await page.getByTestId('server-install').click()
    await expect(page.getByTestId('server-step').first()).toBeVisible()
    await expect(box).toHaveAttribute('data-stage', 'done', { timeout: 60_000 })

    // 6. Done: paired like a copied link, without one ever on screen.
    await expect(page.locator('[data-testid="host-row"][data-host="mac-pro"]')).toContainText('Online')
    await expect(page.getByTestId('settings')).not.toContainText('code=')
    await expect(page.getByTestId('agents')).toContainText('On mac-pro')
    await expect(page.getByTestId('server-create-bot')).toHaveText('Make an agent on mac-pro')
    await themedShot(page, 'server-wizard-done')
    const plist = readFileSync(join(remote, 'mac-pro/home/Library/LaunchAgents/org.bosun.server.plist'), 'utf8')
    expect(plist).toContain('<key>BOSUN_BIND</key><string>127.0.0.1</string>')
    expect(plist).toContain(`<key>BOSUN_PORT</key><string>${port}</string>`)
    expect(existsSync(pidFile)).toBe(true)

    // A bot on it: the New bot dialog with mac-pro picked.
    await page.getByTestId('server-create-bot').click()
    await page.getByTestId('create-bot-kind').getByRole('button', { name: /Personal/ }).click()
    await expect(page.getByTestId('bot-host')).toHaveValue(/^h_/)
    await expect(page.getByTestId('bot-host').locator('option:checked')).toHaveText(/mac-pro/i)
    await page.keyboard.press('Escape')
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="hosts"]').click()

    // Checked again, it is there: the one card is "use it" (pair only), Reinstall secondary.
    await page.getByTestId('server-add').click()
    await choice('m1').click()
    await page.getByTestId('server-connect').click()
    await expect(page.getByTestId('server-already')).toContainText('running')
    await page.getByTestId('server-next').click()
    await expect(page.getByTestId('server-method')).toHaveCount(1)
    await expect(method('pair')).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByTestId('server-networks')).toHaveCount(0)
    await themedShot(page, 'server-wizard-pair')
    await page.getByTestId('server-reinstall').click()
    await expect(page.getByTestId('server-method')).toHaveCount(3)
    await page.getByTestId('server-cancel-flow').click()

    // The red X asks how: stop is picked first and keeps its data; removing it completely
    // waits for the name to be typed.
    await page.getByRole('button', { name: 'Remove mac-pro' }).click()
    await expect(page.getByTestId('remove-host-way')).toHaveCount(3)
    await expect(page.locator('[data-testid="remove-host-way"][data-way="stop"]')).toHaveAttribute('aria-checked', 'true')
    await page.locator('[data-testid="remove-host-way"][data-way="wipe"]').click()
    await expect(page.getByTestId('remove-host-confirm')).toBeDisabled()
    await page.getByTestId('remove-host-typed').fill('mac-pro')
    await expect(page.getByTestId('remove-host-confirm')).toBeEnabled()
    await themedShot(page, 'server-remove')
    await page.locator('[data-testid="remove-host-way"][data-way="stop"]').click()
    await page.getByTestId('remove-host-confirm').click()
    await expect(page.locator('[data-testid="host-row"][data-host="mac-pro"]')).toHaveCount(0)
    expect(existsSync(pidFile)).toBe(false)
    expect(existsSync(join(remote, 'mac-pro/home/.bosun-server/data'))).toBe(true)
    expect(existsSync(join(remote, 'mac-pro/home/Library/LaunchAgents/org.bosun.server.plist'))).toBe(false)
  } finally {
    await s.cleanup()
  }
})
