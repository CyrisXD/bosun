// Build what ships: the daemon and CLI (release), the app, then the installers.
//   node scripts/package.mjs                 this machine's OS and chip
//   node scripts/package.mjs --arch x64      another chip (macOS: both build here; Linux: needs cargo-zigbuild)
//   node scripts/package.mjs --dir           the unpacked app only (fast; for a look or a test)
//   node scripts/package.mjs --sign          macOS: sign with this Mac's Developer ID and notarize
//
// --sign uses the "Developer ID Application" certificate in the keychain and, to notarize, the
// notarytool profile named in APPLE_KEYCHAIN_PROFILE (default `bosun-notary`; make it once with
// `xcrun notarytool store-credentials bosun-notary --apple-id <you> --team-id <TEAM>`). CI gives
// the certificate and the Apple ID in the environment instead (CSC_LINK and the APPLE_ ones).
// Output: apps/desktop/release/. Also a `bosund-<version>-<os>-<arch>.tar.gz` (daemon and CLI),
// which "Add a server" in a packaged app downloads for a machine that is not like this one.
import { execFileSync } from 'node:child_process'
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, rmSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const desktop = join(root, 'apps/desktop')
const args = process.argv.slice(2)
const flag = (name) => (args.includes(name) ? (args.splice(args.indexOf(name), 1), true) : false)
const value = (name, or) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : or)
const arch = value('--arch', process.arch)
const dirOnly = flag('--dir')
const skipBuild = flag('--skip-cargo')
const sign = flag('--sign')
if (!['arm64', 'x64'].includes(arch)) throw new Error(`--arch must be arm64 or x64, not ${arch}`)
if (!['darwin', 'linux'].includes(process.platform)) throw new Error('Packages are built on macOS and Linux only.')

const mac = process.platform === 'darwin'
const os = mac ? 'mac' : 'linux'
const cpu = arch === 'arm64' ? 'aarch64' : 'x86_64'
const run = (cmd, argv, cwd = root, env = {}) => {
  console.log(`\n$ ${cmd} ${argv.join(' ')}`)
  execFileSync(cmd, argv, { cwd, stdio: 'inherit', env: { ...process.env, ...env } })
}
const read = (cmd, argv) => {
  try {
    return execFileSync(cmd, argv, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })
  } catch (e) {
    return `${e.stdout ?? ''}${e.stderr ?? ''}`
  }
}
const has = (cmd, argv) => {
  try {
    execFileSync(cmd, argv, { stdio: 'ignore' })
    return true
  } catch {
    return false
  }
}

// --sign: this Mac's own Developer ID, named so electron-builder takes that one and no other.
const signEnv = {}
if (sign) {
  if (!mac) throw new Error('--sign is for macOS.')
  const found = /"(Developer ID Application: [^"]+)"/.exec(read('security', ['find-identity', '-v', '-p', 'codesigning']))
  if (!found) throw new Error('No "Developer ID Application" certificate in the keychain. Make one in Xcode: Settings > Accounts > Manage Certificates > + > Developer ID Application.')
  // electron-builder wants the name without the kind in front.
  signEnv.CSC_NAME = found[1].replace(/^Developer ID Application: /, '')
  const apple = ['APPLE_ID', 'APPLE_API_KEY', 'APPLE_KEYCHAIN_PROFILE'].some((k) => process.env[k])
  if (!apple) signEnv.APPLE_KEYCHAIN_PROFILE = 'bosun-notary'
}

// Linux ships static (musl) binaries: one build runs on every distribution, and on servers.
const zig = !mac && has('cargo-zigbuild', ['--version'])
const native = arch === process.arch
const triple = mac ? `${cpu}-apple-darwin` : `${cpu}-unknown-linux-musl`
let binDir
if (native && (mac || !zig)) {
  // This machine's own build, in the usual target folder.
  if (!mac) console.warn("cargo-zigbuild is not installed: building for this machine's own libc. A release uses the static build.")
  if (!skipBuild) run('cargo', ['build', '--release', '--locked', '-p', 'bosund', '-p', 'bosun-cli'])
  binDir = join(root, 'target/release')
} else {
  if (!mac && !zig) throw new Error('Building for another chip on Linux needs cargo-zigbuild (cargo install cargo-zigbuild, and zig).')
  if (!skipBuild) run('cargo', [mac ? 'build' : 'zigbuild', '--release', '--locked', '--target', triple, '-p', 'bosund', '-p', 'bosun-cli'])
  binDir = join(root, 'target', triple, 'release')
}

const version = JSON.parse(readFileSync(join(desktop, 'package.json'), 'utf8')).version
const cargoVersion = /^version = "(.+)"$/m.exec(readFileSync(join(root, 'Cargo.toml'), 'utf8'))?.[1]
if (cargoVersion !== version) throw new Error(`Cargo.toml says ${cargoVersion} but apps/desktop/package.json says ${version}.`)

const out = join(desktop, 'build/bin', `${os}-${arch}`)
rmSync(out, { recursive: true, force: true })
mkdirSync(out, { recursive: true })
for (const name of ['bosund', 'bosun', 'bosun-fake-harness']) {
  const from = join(binDir, name)
  if (!existsSync(from)) throw new Error(`${from} is missing.`)
  copyFileSync(from, join(out, name))
  chmodSync(join(out, name), 0o755)
}

run('pnpm', ['--filter', 'desktop', 'build'])
const builder = ['exec', 'electron-builder', '--config', 'electron-builder.config.mjs', `--${arch}`, '--publish', 'never']
if (dirOnly) builder.push('--dir')

const signed = mac && Boolean(sign || process.env.CSC_LINK || process.env.CSC_NAME)
// No Developer ID asked for: never go looking for one in the keychain.
run('pnpm', builder, desktop, signed ? signEnv : { CSC_IDENTITY_AUTO_DISCOVERY: 'false' })

// A signed Mac build is checked here, not by the first person who downloads it: the signature
// holds for every file in the app, Gatekeeper takes it, and the notary's ticket is stapled on.
const app = join(desktop, 'release', arch === 'arm64' ? 'mac-arm64' : 'mac', 'Bosun.app')
if (signed) {
  run('codesign', ['--verify', '--deep', '--strict', '--verbose=2', app])
  run('spctl', ['--assess', '--type', 'execute', '--verbose=2', app])
  run('xcrun', ['stapler', 'validate', app])
}

if (!dirOnly) {
  const tar = join(desktop, 'release', `bosund-${version}-${mac ? 'macos' : 'linux'}-${arch}.tar.gz`)
  // The daemon a Mac server gets is the signed one out of the app, so its Keychain items stay
  // its own from one version to the next.
  run('tar', ['-czf', tar, '-C', signed ? join(app, 'Contents/Resources') : out, 'bosund', 'bosun'])
}
console.log(`\nDone: ${join(desktop, 'release')}`)
