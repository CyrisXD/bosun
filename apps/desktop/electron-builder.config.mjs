// What electron-builder packs. Run it through `node scripts/package.mjs`, which builds the daemon
// and the app first and puts `bosund`, `bosun` and the demo's agent in build/bin/<os>-<arch>.
//
// macOS signing: with a Developer ID in the environment (CSC_LINK or CSC_NAME, as electron-builder
// reads them) the build is signed with the hardened runtime and notarized (APPLE_ID,
// APPLE_APP_SPECIFIC_PASSWORD, APPLE_TEAM_ID, or an API key, or a notarytool profile in
// APPLE_KEYCHAIN_PROFILE). `node scripts/package.mjs --sign` sets these from this Mac's keychain.
// Without one it is signed ad hoc: it runs, but Gatekeeper asks the first time (see the README).
const developerId = Boolean(process.env.CSC_LINK || process.env.CSC_NAME)

export default {
  appId: 'nz.sudolabs.bosun',
  productName: 'Bosun',
  copyright: 'Copyright © 2026 Sudolabs. Free software under the AGPL-3.0.',
  directories: { output: 'release', buildResources: 'build' },
  // Everything the app needs is bundled into out/ by electron-vite: no node_modules ship.
  files: ['out/**/*', 'package.json', '!**/node_modules/**'],
  asar: true,
  extraResources: [{ from: 'build/bin/${os}-${arch}', to: '.', filter: ['bosund', 'bosun', 'bosun-fake-harness'] }],
  artifactName: 'Bosun-${version}-${os}-${arch}.${ext}',
  // One update file name (latest*.yml) whatever the version says; betas are found by their tag.
  detectUpdateChannel: false,
  publish: [{ provider: 'github', owner: 'CyrisXD', repo: 'bosun' }],
  mac: {
    category: 'public.app-category.developer-tools',
    icon: 'resources/icon.png',
    target: ['dmg', 'zip'],
    darkModeSupport: true,
    ...(developerId
      ? { hardenedRuntime: true, entitlements: 'build/entitlements.mac.plist', entitlementsInherit: 'build/entitlements.mac.plist', notarize: true }
      : { identity: '-', hardenedRuntime: false, notarize: false }),
    extendInfo: {
      NSAppleEventsUsageDescription: 'Agents you run in Bosun may control other apps when you allow it.',
      LSMinimumSystemVersion: '13.0',
    },
  },
  // The install window: our own picture (build/dmg-background.svg, drawn to background.png and
  // its @2x by scripts/dmg-background.mjs), the app on the left and Applications on the right,
  // where the picture's arrow points. The volume is called Bosun, not Bosun 0.1.0-arm64.
  dmg: {
    sign: false,
    title: '${productName}',
    background: 'build/background.png',
    window: { width: 660, height: 420 },
    iconSize: 112,
    iconTextSize: 13,
    contents: [
      { x: 180, y: 190, type: 'file' },
      { x: 480, y: 190, type: 'link', path: '/Applications' },
    ],
  },
  linux: {
    category: 'Development',
    // One file per size the icon theme knows: a lone 1024 px picture lands in a folder no desktop looks in.
    icon: 'resources/icons',
    target: ['AppImage', 'deb'],
    maintainer: 'Sudolabs <bosun@sudolabs.nz>',
    synopsis: 'Run and manage AI coding agents',
    description: 'Bosun runs AI coding agents on your own machines: projects, workers, routines and a vault, with a daemon that keeps working while the window is closed.',
    executableName: 'bosun-desktop',
    desktop: { entry: { Name: 'Bosun', StartupWMClass: 'Bosun' } },
  },
  // The package is `bosun`, not this workspace's name; the program stays `bosun-desktop`, beside the `bosun` CLI.
  // The sound library and `libgbm1` are not in electron-builder's own list, and the app does not
  // start without them (a desktop has them; a lean install may not). The sound library by its new
  // name first: on Ubuntu 24.04 a bare `libasound2` is met by an OSS stand-in, not the real one.
  deb: { packageName: 'bosun', depends: ['libgtk-3-0', 'libnotify4', 'libnss3', 'libxss1', 'libxtst6', 'xdg-utils', 'libatspi2.0-0', 'libuuid1', 'libsecret-1-0', 'libasound2t64 | libasound2', 'libgbm1'], recommends: ['git', 'bubblewrap'] },
}
