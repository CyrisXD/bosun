import { expect, test } from '@playwright/test'
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { launch, shot } from './helpers'

const JPEG = join(import.meta.dirname, 'fixtures/picture.jpg')
const UDID = 'AAAA-1111'

function script(dir: string, name: string, body: string): void {
  writeFileSync(join(dir, name), `#!/bin/sh\nLOG="${dir}/log"\n${body}`)
  chmodSync(join(dir, name), 0o755)
}

test('devices: an iOS simulator boots, streams live and takes taps and typing; setup is one click', async () => {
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
case "$1" in --detach) echo '{"streamUrl":"http://127.0.0.1:${port}/stream.mjpeg"}' ;; esac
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
    rpc('bot.create', { name: 'Tester', colour: '#44e3ff', kind: 'personal' })

    // Before setup, the Devices view says so first: above the list, and beside the picked device.
    await page.getByTestId('open-devices').click()
    const view = page.getByTestId('devices')
    const iosList = view.getByTestId('devices-ios')
    await expect(iosList.getByTestId('sim-setup')).toBeVisible()
    const setupY = (await iosList.getByTestId('sim-setup').boundingBox())!.y
    const rowY = (await iosList.getByTestId('device-row').first().boundingBox())!.y
    expect(setupY).toBeLessThan(rowY)
    await expect(view.getByTestId('device-needs-setup')).toContainText('Set up to tap and type')
    await shot(page, 'devices-needs-setup.png')
    await page.keyboard.press('Escape')
    await expect(view).toHaveCount(0)

    // Settings, Local tools: iOS is one click away; Android needs the Android tools set up.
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

    // The Devices view: boot, then the live stream; a click taps, a drag swipes, the field types.
    const devices = page.getByTestId('devices')
    await expect(devices).toBeVisible()
    const row = devices.locator(`[data-testid="device-row"][data-device="ios:${UDID}"]`)
    await expect(row).toContainText('iPhone 17')
    await expect(devices.getByTestId('device-needs-setup')).toHaveCount(0)
    await devices.getByTestId('device-boot').click()
    await expect(row).toHaveAttribute('data-state', 'booted')
    const screen = devices.getByTestId('device-screen')
    await expect(screen).toHaveAttribute('data-mode', 'stream')
    await expect.poll(() => screen.locator('img').evaluate((i) => (i as HTMLImageElement).naturalWidth)).toBeGreaterThan(0)
    await shot(page, 'devices-ios.png')
    const box = (await screen.boundingBox())!
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 4)
    await expect.poll(log).toMatch(new RegExp(`serve-sim tap 0\\.5\\d+ 0\\.2\\d+ -d ${UDID}`))
    await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.8)
    await page.mouse.down()
    await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.3, { steps: 5 })
    await page.mouse.up()
    await expect.poll(log).toContain('serve-sim gesture [{"type":"begin"')
    await devices.getByTestId('device-type').fill('hello')
    await devices.getByTestId('device-type').press('Enter')
    await expect.poll(log).toContain(`serve-sim type -d ${UDID} -- hello`)
    await devices.getByTestId('device-home').click()
    await expect.poll(log).toContain(`serve-sim button home -d ${UDID}`)
    await devices.getByTestId('device-shutdown').click()
    await expect(row).toHaveAttribute('data-state', 'shutdown')
  } finally {
    await t.close()
    server.close()
    rmSync(dir, { recursive: true, force: true })
  }
})
