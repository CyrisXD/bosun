// Draws Bosun's app icon (the bot's face on its dark tile) and writes the PNGs the apps use:
//   apps/desktop/resources/icon.png   macOS shape: a rounded tile with room around it
//   apps/mobile/ios/.../AppIcon-512@2x.png   full square, iOS rounds it itself
// Run: node scripts/icons.mjs   (uses the Chromium that Playwright installed)
import { createRequire } from 'node:module'
import { writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const { chromium } = createRequire(join(root, 'apps/desktop/package.json'))('@playwright/test')

const BLUE = '#3d8bff'
const CORE = '#96c0ff'

/** The icon as SVG on a 1024 canvas. `tile`: the tile's box and corner radius. */
function svg({ x, y, size, radius, shadow }) {
  // The face is drawn on a 92-unit tile, as BotFace does; `u` turns its units into pixels.
  const u = size / 92
  const px = (v) => x + (v - 4) * u
  const py = (v) => y + (v - 4) * u
  const eye = (cx) => `<ellipse cx="${px(cx)}" cy="${py(46)}" rx="${7.6 * u}" ry="${8.8 * u}" fill="${CORE}"/>`
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#202b38"/><stop offset="1" stop-color="#0a0e13"/></linearGradient>
    <radialGradient id="warm" cx=".5" cy=".52" r=".6"><stop offset="0" stop-color="${BLUE}" stop-opacity=".3"/><stop offset="1" stop-color="${BLUE}" stop-opacity="0"/></radialGradient>
    <filter id="glow" x="-60%" y="-60%" width="220%" height="220%" color-interpolation-filters="sRGB">
      <feGaussianBlur in="SourceAlpha" stdDeviation="${2.4 * u}" result="near"/><feGaussianBlur in="SourceAlpha" stdDeviation="${6.5 * u}" result="far"/>
      <feFlood flood-color="${BLUE}"/><feComposite in2="near" operator="in" result="g"/>
      <feFlood flood-color="${BLUE}" flood-opacity=".6"/><feComposite in2="far" operator="in" result="h"/>
      <feMerge><feMergeNode in="h"/><feMergeNode in="g"/><feMergeNode in="g"/><feMergeNode in="SourceGraphic"/></feMerge>
    </filter>
    <filter id="drop" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="12" stdDeviation="14" flood-color="#000" flood-opacity=".35"/></filter>
  </defs>
  <g ${shadow ? 'filter="url(#drop)"' : ''}>
    <rect x="${x}" y="${y}" width="${size}" height="${size}" rx="${radius}" fill="url(#tile)"/>
    <rect x="${x}" y="${y}" width="${size}" height="${size}" rx="${radius}" fill="url(#warm)"/>
  </g>
  ${radius ? `<rect x="${x + 3}" y="${y + 3}" width="${size - 6}" height="${size - 6}" rx="${radius - 3}" fill="none" stroke="#fff" stroke-opacity=".08" stroke-width="6"/>` : ''}
  <g filter="url(#glow)">
    ${eye(33)}${eye(67)}
    <path d="M${px(43)} ${py(64.5)} Q${px(50)} ${py(70.5)} ${px(57)} ${py(64.5)}" fill="none" stroke="${CORE}" stroke-width="${3.4 * u}" stroke-linecap="round"/>
  </g>
</svg>`
}

const icons = [
  { file: 'apps/desktop/resources/icon.png', tile: { x: 100, y: 100, size: 824, radius: 186, shadow: true }, clear: true },
  { file: 'apps/mobile/ios/App/App/Assets.xcassets/AppIcon.appiconset/AppIcon-512@2x.png', tile: { x: 0, y: 0, size: 1024, radius: 0, shadow: false }, clear: false },
]

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 1024, height: 1024 }, deviceScaleFactor: 1 })
for (const icon of icons) {
  await page.setContent(`<body style="margin:0;background:${icon.clear ? 'transparent' : '#0a0e13'}">${svg(icon.tile)}</body>`)
  writeFileSync(join(root, icon.file), await page.screenshot({ omitBackground: icon.clear }))
  console.log('wrote', icon.file)
}
await browser.close()
