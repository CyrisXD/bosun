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
