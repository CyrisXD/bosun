// Install the daemon as a user service, so it runs at login. Only on the owner's click.
// macOS: a launchd agent. Linux: a systemd user service, or an autostart entry where there is no systemd.
import { execFile } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { homedir, userInfo } from 'node:os'
import { join } from 'node:path'

const LABEL = 'nz.sudolabs.bosund'

function exec(cmd: string, args: string[]): Promise<{ ok: boolean; stderr: string }> {
  return new Promise((done) => {
    execFile(cmd, args, { timeout: 15_000 }, (err, _out, stderr) => done({ ok: !err, stderr: String(stderr).trim() || (err?.message ?? '') }))
  })
}

async function installLaunchd(bin: string, home: string): Promise<string> {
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
  const r = await exec('launchctl', ['bootstrap', `gui/${userInfo().uid}`, plist])
  if (!r.ok && !/already (loaded|bootstrapped)|in progress/i.test(r.stderr)) throw new Error(r.stderr)
  return plist
}

/** A value inside double quotes in a systemd unit: `%` is a specifier there. */
const unitQuoted = (s: string): string => `"${s.replace(/[\\"]/g, (c) => `\\${c}`).replace(/%/g, '%%')}"`
/** The same for a desktop entry's Exec line, which also reads `$` and backticks. */
const entryQuoted = (s: string): string => `"${s.replace(/[\\"$`]/g, (c) => `\\${c}`).replace(/%/g, '%%')}"`

/** The systemd unit's text. Exported for its test. */
export function systemdUnit(bin: string, home: string, path: string): string {
  return `[Unit]
Description=Bosun daemon
After=network.target

[Service]
ExecStart=${unitQuoted(bin).replace(/\$/g, '$$$$')}
Environment=${unitQuoted(`BOSUN_HOME=${home}`)}
Environment=${unitQuoted(`PATH=${path}`)}
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
`
}

async function installLinux(bin: string, home: string): Promise<string> {
  const config = process.env.XDG_CONFIG_HOME || join(homedir(), '.config')
  const path = process.env.PATH ?? '/usr/local/bin:/usr/bin:/bin'
  // No `--now`: a daemon the app started is already running, and a second one would only give way.
  const systemd = await exec('systemctl', ['--user', 'show-environment'])
  if (systemd.ok) {
    const dir = join(config, 'systemd/user')
    mkdirSync(dir, { recursive: true })
    const unit = join(dir, 'bosund.service')
    writeFileSync(unit, systemdUnit(bin, home, path))
    await exec('systemctl', ['--user', 'daemon-reload'])
    const r = await exec('systemctl', ['--user', 'enable', 'bosund.service'])
    if (!r.ok) throw new Error(r.stderr)
    return unit
  }
  // No systemd for this user: the desktop starts it with the session.
  const dir = join(config, 'autostart')
  mkdirSync(dir, { recursive: true })
  const entry = join(dir, 'bosund.desktop')
  writeFileSync(
    entry,
    `[Desktop Entry]\nType=Application\nName=Bosun daemon\nComment=Keeps Bosun's agents working\nExec=env ${entryQuoted(`BOSUN_HOME=${home}`)} ${entryQuoted(bin)}\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n`,
  )
  return entry
}

export function installService(bin: string, home: string): Promise<string> {
  if (process.platform === 'darwin') return installLaunchd(bin, home)
  if (process.platform === 'linux') return installLinux(bin, home)
  return Promise.reject(new Error('Start at login is set up for macOS and Linux only.'))
}
