// pnpm may skip Electron's install script. Fetch the binary if it is missing.
import { execFileSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'

const require = createRequire(join(process.cwd(), 'package.json'))
const dir = dirname(require.resolve('electron/package.json'))
if (!existsSync(join(dir, 'path.txt'))) {
  console.log('fetching the Electron binary...')
  execFileSync(process.execPath, [join(dir, 'install.js')], { stdio: 'inherit' })
}

// On macOS the Dock names a running app after its bundle, so in development it said "Electron".
// Name the development bundle Bosun, then sign it again (ad hoc, as it came): the Info.plist is
// part of the signature.
if (process.platform === 'darwin') {
  const app = join(dir, 'dist/Electron.app')
  const plist = join(app, 'Contents/Info.plist')
  const read = (key) => {
    try {
      return execFileSync('/usr/libexec/PlistBuddy', ['-c', `Print :${key}`, plist], { encoding: 'utf8' }).trim()
    } catch {
      return ''
    }
  }
  if (existsSync(plist) && (read('CFBundleName') !== 'Bosun' || read('CFBundleDisplayName') !== 'Bosun')) {
    for (const key of ['CFBundleName', 'CFBundleDisplayName']) {
      execFileSync('/usr/libexec/PlistBuddy', ['-c', `Set :${key} Bosun`, plist])
    }
    execFileSync('codesign', ['--force', '--deep', '--sign', '-', app], { stdio: 'ignore' })
    // Let Launch Services see the new name.
    execFileSync('/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister', ['-f', app], { stdio: 'ignore' })
    console.log('named the development Electron app Bosun')
  }
}
