// Build what ships: the daemon and CLI (release), the app, then the installers.
//   node scripts/package.mjs                 this machine's OS and chip
//   node scripts/package.mjs --arch x64      another chip (macOS: both build here; Linux: needs cargo-zigbuild)
//   node scripts/package.mjs --dir           the unpacked app only (fast; for a look or a test)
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
if (!['arm64', 'x64'].includes(arch)) throw new Error(`--arch must be arm64 or x64, not ${arch}`)
if (!['darwin', 'linux'].includes(process.platform)) throw new Error('Packages are built on macOS and Linux only.')

const mac = process.platform === 'darwin'
const os = mac ? 'mac' : 'linux'
const cpu = arch === 'arm64' ? 'aarch64' : 'x86_64'
const run = (cmd, argv, cwd = root, env = {}) => {
  console.log(`\n$ ${cmd} ${argv.join(' ')}`)
  execFileSync(cmd, argv, { cwd, stdio: 'inherit', env: { ...process.env, ...env } })
}
const has = (cmd, argv) => {
  try {
    execFileSync(cmd, argv, { stdio: 'ignore' })
    return true
  } catch {
    return false
  }
}

// Linux ships static (musl) binaries: one build runs on every distribution, and on servers.
const zig = !mac && has('cargo', ['zigbuild', '--version'])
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
// No Developer ID in the environment: never go looking for one in the keychain.
run('pnpm', builder, desktop, process.env.CSC_LINK || process.env.CSC_NAME ? {} : { CSC_IDENTITY_AUTO_DISCOVERY: 'false' })

if (!dirOnly) {
  const tar = join(desktop, 'release', `bosund-${version}-${mac ? 'macos' : 'linux'}-${arch}.tar.gz`)
  run('tar', ['-czf', tar, '-C', out, 'bosund', 'bosun'])
}
console.log(`\nDone: ${join(desktop, 'release')}`)
