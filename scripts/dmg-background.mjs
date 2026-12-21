// Draw the Mac disk image's window background from apps/desktop/build/dmg-background.svg:
// background.png (660 x 420) and background@2x.png beside it. electron-builder joins the two.
//   pnpm --filter desktop exec electron ../../scripts/dmg-background.mjs
import { app, BrowserWindow } from 'electron'
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const build = join(dirname(fileURLToPath(import.meta.url)), '../apps/desktop/build')
const svg = readFileSync(join(build, 'dmg-background.svg'), 'utf8')
const [W, H] = [660, 420]

app.disableHardwareAcceleration()
app.dock?.hide()
// Each picture has a window of its own: closing the first must not end the run.
app.on('window-all-closed', () => {})
// Not awaited at the top: Electron holds `ready` back until this file has finished loading.
app.whenReady().then(draw).then(() => app.quit(), (e) => {
  console.error(e)
  app.exit(1)
})

async function draw() {
  for (const scale of [1, 2]) {
    // Offscreen: one picture pixel per page pixel, whatever screen this Mac has.
    const win = new BrowserWindow({ show: false, width: W * scale, height: H * scale, useContentSize: true, webPreferences: { offscreen: true } })
    const page = `<body style="margin:0;overflow:hidden;background:#0b0c0e"><div style="width:${W}px;height:${H}px;transform:scale(${scale});transform-origin:0 0">${svg}</div></body>`
    // An offscreen page hands over each frame it paints. The first ones are blank, so the page
    // is given a moment and the last frame is the picture.
    let shot = null
    win.webContents.on('paint', (_e, _dirty, image) => (shot = image))
    await win.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(page)}`)
    for (let i = 0; i < 6; i++) {
      await new Promise((r) => setTimeout(r, 200))
      win.webContents.invalidate()
    }
    await new Promise((r) => setTimeout(r, 300))
    if (!shot) throw new Error('the page was never painted')
    const size = shot.getSize()
    if (size.width !== W * scale || size.height !== H * scale) throw new Error(`drew ${size.width} x ${size.height}, not ${W * scale} x ${H * scale}`)
    writeFileSync(join(build, scale === 1 ? 'background.png' : 'background@2x.png'), shot.toPNG())
    win.destroy()
  }
}
