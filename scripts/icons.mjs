// Draws Bosun's app icon (the bot's face on its near-black tile, under a glass sheen) and writes the PNGs the apps use:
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
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#16191e"/><stop offset="1" stop-color="#040506"/></linearGradient>
    <filter id="glow" x="-60%" y="-60%" width="220%" height="220%" color-interpolation-filters="sRGB">
      <feGaussianBlur in="SourceAlpha" stdDeviation="${2.4 * u}" result="near"/><feGaussianBlur in="SourceAlpha" stdDeviation="${6.5 * u}" result="far"/>
      <feFlood flood-color="${BLUE}"/><feComposite in2="near" operator="in" result="g"/>
      <feFlood flood-color="${BLUE}" flood-opacity=".28"/><feComposite in2="far" operator="in" result="h"/>
      <feMerge><feMergeNode in="h"/><feMergeNode in="g"/><feMergeNode in="g"/><feMergeNode in="SourceGraphic"/></feMerge>
    </filter>
    <clipPath id="clip"><rect x="${x}" y="${y}" width="${size}" height="${size}" rx="${radius}"/></clipPath>
    <linearGradient id="sheen" x1="0" y1="0" x2="0" y2="1"><stop offset=".45" stop-color="#fff" stop-opacity=".24"/><stop offset=".8" stop-color="#fff" stop-opacity=".07"/><stop offset="1" stop-color="#fff" stop-opacity=".04"/></linearGradient>
    <linearGradient id="rim" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".5"/><stop offset=".3" stop-color="#fff" stop-opacity=".08"/><stop offset=".8" stop-color="#fff" stop-opacity=".04"/><stop offset="1" stop-color="#fff" stop-opacity=".16"/></linearGradient>
    <linearGradient id="floor" x1="0" y1="0" x2="0" y2="1"><stop offset=".6" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#fff" stop-opacity=".06"/></linearGradient>
    <filter id="grain" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency=".9" numOctaves="2" seed="7"/><feColorMatrix values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 .05 0"/></filter>
    <filter id="drop" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="12" stdDeviation="14" flood-color="#000" flood-opacity=".35"/></filter>
  </defs>
  <g ${shadow ? 'filter="url(#drop)"' : ''}>
    <rect x="${x}" y="${y}" width="${size}" height="${size}" rx="${radius}" fill="url(#tile)"/>
  </g>
  <g filter="url(#glow)">
    ${eye(33)}${eye(67)}
    <path d="M${px(43)} ${py(64.5)} Q${px(50)} ${py(70.5)} ${px(57)} ${py(64.5)}" fill="none" stroke="${CORE}" stroke-width="${3.4 * u}" stroke-linecap="round"/>
  </g>
  <g clip-path="url(#clip)">
    <!-- Glass: a curved sheen over the top half, a faint light at the bottom edge, a lit rim. -->
    <rect x="${x}" y="${y}" width="${size}" height="${size}" filter="url(#grain)"/>
    <ellipse cx="${x + size / 2}" cy="${y - size * 0.42}" rx="${size * 1.05}" ry="${size * 0.9}" fill="url(#sheen)"/>
    <rect x="${x}" y="${y}" width="${size}" height="${size}" fill="url(#floor)"/>
    <rect x="${x + 4}" y="${y + 4}" width="${size - 8}" height="${size - 8}" rx="${Math.max(radius - 4, 0)}" fill="none" stroke="url(#rim)" stroke-width="${radius ? 5 : 4}"/>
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
