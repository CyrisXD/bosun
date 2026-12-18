import { expect, test } from '@playwright/test'
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, say, shot } from './helpers'

const JPEG = join(import.meta.dirname, 'fixtures/picture.jpg')
const UDID = 'AAAA-1111'

function script(dir: string, name: string, body: string): void {
  writeFileSync(join(dir, name), `#!/bin/sh\nLOG="${dir}/log"\n${body}`)
  chmodSync(join(dir, name), 0o755)
}

test('simulator: in an agent\'s panel; it boots, streams live, takes taps and typing; setup is one click; the panel follows the agent', async () => {
  test.setTimeout(60_000)
  // A stand-in for serve-sim's MJPEG stream.
  const jpeg = readFileSync(JPEG)
  const server = createServer((_, res) => {
    res.writeHead(200, { 'Content-Type': 'multipart/x-mixed-replace; boundary=frame' })
    const send = () => res.write(Buffer.concat([Buffer.from(`--frame\r\nContent-Type: image/jpeg\r\nContent-Length: ${jpeg.length}\r\n\r\n`), jpeg, Buffer.from('\r\n')]))
    send()
    const t = setInterval(send, 200)
    res.on('close', () => clearInterval(t))
  })
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok))
  const port = (server.address() as AddressInfo).port
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'bosun-sim-')))
  mkdirSync(dir, { recursive: true })
  script(
    dir,
    'xcrun',
    `echo "xcrun $*" >> "$LOG"
case "$2" in
  list) s=Shutdown; [ -f "$LOG.booted" ] && s=Booted
    echo '{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-26-2":[{"udid":"${UDID}","name":"iPhone 17","state":"'$s'"}]}}' ;;
  boot) touch "$LOG.booted" ;;
  shutdown) rm -f "$LOG.booted" ;;
esac
`,
  )
  script(dir, 'brew', 'echo "brew $*" >> "$LOG"')
  // npm "installs" serve-sim, whose --detach points at the stand-in stream.
  script(
    dir,
    'npm',
    `echo "npm $*" >> "$LOG"; sleep 1
cat > "${dir}/serve-sim" <<'EOF'
#!/bin/sh
echo "serve-sim $*" >> "${dir}/log"
case "$1" in
  --detach) echo '{"streamUrl":"http://127.0.0.1:${port}/stream.mjpeg"}' ;;
  ax) echo '{"screen":{"width":400,"height":800},"nodes":[{"ref":"@e1","role":"button","label":"Sign In","center":{"x":200,"y":400}}]}' ;;
esac
EOF
chmod +x "${dir}/serve-sim"`,
  )
  const log = (): string => {
    try {
      return readFileSync(join(dir, 'log'), 'utf8')
    } catch {
      return ''
    }
  }
  const t = await launch({ BOSUN_SIM_BIN: dir })
  const { app, page, rpc } = t
  try {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setSize(1360, 900))
    await rpc('bot.create', { name: 'Tester', colour: '#44e3ff', kind: 'personal' })
    await page.locator('[data-testid="bot-row"][data-bot="Tester"]').click()
    // No Devices button in the sidebar any more: the simulator lives in each agent's panel.
    await expect(page.getByTestId('open-devices')).toHaveCount(0)

    // Before setup, the Simulator mode says what is needed first.
    await page.getByTestId('mode-device').click()
    const mode = page.getByTestId('device-mode')
    await expect(mode).toHaveAttribute('data-device', `ios:${UDID}`)
    await expect(mode.getByTestId('device-needs-setup')).toContainText('Set up to tap and type')
    await shot(page, 'simulator-needs-setup.png')

    // Settings, Tools: iOS is one click away; Android needs the Android tools set up.
    await page.getByTestId('open-settings').click()
    await page.locator('[data-settings-tab="tools"]').click()
    const ios = page.locator('[data-testid="sim-tool"][data-platform="ios"]')
    await expect(ios).toHaveAttribute('data-state', 'setup')
    await expect(ios).toContainText('Installs serve-sim (Apache 2.0) with npm')
    await expect(page.locator('[data-testid="sim-tool"][data-platform="android"]')).toHaveAttribute('data-state', 'setup')
    await shot(page, 'local-tools-devices.png')
    await ios.getByTestId('sim-setup-start').click()
    await expect(ios).toContainText('Installing serve-sim')
    await expect(ios).toHaveAttribute('data-state', 'ready', { timeout: 15_000 })
    await expect(ios).toContainText('Ready · 1 device')
    await ios.getByTestId('sim-open-devices').click()

    // Back in the panel: start it, then the live stream; a click taps, a drag swipes, the field types.
    await expect(mode).toBeVisible()
    await expect(mode.getByTestId('device-needs-setup')).toHaveCount(0)
    await expect(page.getByTestId('device-pick')).toHaveValue(`ios:${UDID}`)
    await page.getByTestId('device-boot').click()
    await expect(mode).toHaveAttribute('data-state', 'booted')
    const screen = mode.getByTestId('device-screen')
    await expect(screen).toHaveAttribute('data-mode', 'stream')
    await expect.poll(() => screen.locator('img').evaluate((i) => (i as HTMLImageElement).naturalWidth)).toBeGreaterThan(0)
    await shot(page, 'simulator-panel.png')
    // The picture as drawn (a narrow panel letterboxes it): taps are measured on it, not the frame.
    const box = await screen.locator('img').evaluate((i) => {
      const img = i as HTMLImageElement
      const r = img.getBoundingClientRect()
      const k = Math.min(r.width / img.naturalWidth, r.height / img.naturalHeight)
      const [width, height] = [img.naturalWidth * k, img.naturalHeight * k]
      return { x: r.left + (r.width - width) / 2, y: r.top + (r.height - height) / 2, width, height }
    })
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 4)
    await expect.poll(log).toMatch(new RegExp(`serve-sim tap 0\\.5\\d+ 0\\.2\\d+ -d ${UDID}`))
    await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.8)
    await page.mouse.down()
    await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.3, { steps: 5 })
    await page.mouse.up()
    await expect.poll(log).toContain('serve-sim gesture [{"type":"begin"')
    await mode.getByTestId('device-type').fill('hello')
    await mode.getByTestId('device-type').press('Enter')
    await expect.poll(log).toContain(`serve-sim type -d ${UDID} -- hello`)
    await mode.getByTestId('device-home').click()
    await expect.poll(log).toContain(`serve-sim button home -d ${UDID}`)

    // The agent uses the device while the owner is on its Overview: the panel goes to the Simulator.
    await page.getByTestId('mode-overview').click()
    await say(page, '[[show:sim_inspect {}]] [[do:sim_act {"actions":[{"type":"tap","ref":"@e1"}]}]]')
    await expect(page.getByTestId('device-mode')).toBeVisible()
    await expect(page.getByTestId('opened-by')).toContainText('Opened by Tester')
    await expect.poll(log).toContain(`serve-sim tap 0.5000 0.5000 -d ${UDID}`)

    await page.getByTestId('device-shutdown').click()
    await expect(mode).toHaveAttribute('data-state', 'shutdown')
  } finally {
    await t.close()
    server.close()
    rmSync(dir, { recursive: true, force: true })
  }
})
