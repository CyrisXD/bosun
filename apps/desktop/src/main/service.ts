// Install the daemon as a launchd user service, so it runs at login. Only on the owner's click.
import { execFile } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { homedir, userInfo } from 'node:os'
import { join } from 'node:path'

const LABEL = 'nz.sudolabs.bosund'

export function installService(bin: string, home: string): Promise<string> {
  if (process.platform !== 'darwin') return Promise.reject(new Error('Start at login is only set up for macOS so far.'))
  const dir = join(homedir(), 'Library/LaunchAgents')
  mkdirSync(dir, { recursive: true })
  const plist = join(dir, `${LABEL}.plist`)
  const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;')
  writeFileSync(
    plist,
    `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>${LABEL}</string>
  <key>ProgramArguments</key><array><string>${esc(bin)}</string></array>
  <key>EnvironmentVariables</key><dict><key>BOSUN_HOME</key><string>${esc(home)}</string><key>PATH</key><string>${esc(process.env.PATH ?? '/usr/bin:/bin')}</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>${esc(join(home, 'logs/launchd.err.log'))}</string>
</dict></plist>
`,
  )
  return new Promise((resolve, reject) => {
    execFile('launchctl', ['bootstrap', `gui/${userInfo().uid}`, plist], (err, _out, stderr) => {
      if (err && !/already (loaded|bootstrapped)|in progress/i.test(stderr)) reject(new Error(stderr.trim() || err.message))
      else resolve(plist)
    })
  })
}
