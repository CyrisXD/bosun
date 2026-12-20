import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { buildReport, issueUrl, redact } from './report'

describe('a problem report', () => {
  it('takes secrets, paths and addresses out', () => {
    const home = '/Users/ann'
    const cases: [string, string][] = [
      ['open /Users/ann/code/app failed', 'open ~/code/app failed'],
      ['read /home/bob/.ssh/config', 'read /home/…/.ssh/config'],
      ['Authorization: Bearer abc.def-123', 'Authorization: Bearer [removed]'],
      ['token=abcd1234 next', 'token=[removed] next'],
      ['{"api_key": "k-123", "name": "x"}', '{"api_key": "[removed]", "name": "x"}'],
      ['key sk-ant-REDACTED used', 'key [removed] used'],
      ['ghp_abcdefghijklmnopqrstuvwxyz0123456789', '[removed]'],
      ['GET https://ann:pw@api.example.com/v1/items?key=1&x=2 200', 'GET https://api.example.com/v1/items?[removed] 200'],
      ['mail ann@example.com now', 'mail [email] now'],
      ['dial 203.0.113.7:443 from 127.0.0.1:7777', 'dial [address]:443 from 127.0.0.1:7777'],
      ['id 0123456789abcdef0123456789abcdef0123 done', 'id [removed] done'],
      ['chat c_12ab34 turn 4 failed: timed out', 'chat c_12ab34 turn 4 failed: timed out'],
      ['open /var/folders/ab/cdefgh/T/bosun/electron/Crashpad/pending failed', 'open /var/folders/ab/cdefgh/T/bosun/electron/Crashpad/pending failed'],
      ['key abcdefghijklmnop/qrstuvwxyz0123456789ABCDEFGH+ij/klmn== end', 'key [removed] end'],
      ['blob /tmp/x/0123456789abcdef0123456789abcdef/file', 'blob [removed]'],
    ]
    for (const [from, to] of cases) expect(redact(from, home), from).toBe(to)
  })

  it('drafts version, system, what happened and the end of the log', () => {
    const dir = mkdtempSync(join(tmpdir(), 'bosun-report-'))
    try {
      mkdirSync(join(dir, 'logs'))
      const lines = Array.from({ length: 60 }, (_, i) => `line ${i} at ${dir}/x token=s3cret${i}`)
      writeFileSync(join(dir, 'logs', 'bosund.log'), lines.join('\n') + '\n')
      const d = buildReport({ what: `The daemon did not start. See ${dir}/logs/bosund.log.`, version: '0.1.0-beta.1', daemon: '0.1.0-beta.0', os: 'linux', arch: 'arm64', bosunHome: dir, userHome: dir, dumps: `${dir}/Crashpad` })
      expect(d.title).toBe('The daemon did not start. See ~/logs/bosund.log.')
      expect(d.body).toContain('- App: 0.1.0-beta.1 (daemon 0.1.0-beta.0)')
      expect(d.body).toContain('- System: linux arm64')
      expect(d.body).toContain('`~/Crashpad` (not attached)')
      expect(d.body).toContain('line 59 at ~/x token=[removed]')
      expect(d.body).not.toContain('line 19 ')
      expect(d.body).toContain('line 20 ')
      expect(d.body).not.toContain('s3cret')
      expect(d.body).not.toContain(dir)
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })

  it('opens as a new issue, and a long text loses its oldest log lines', () => {
    const short = new URL(issueUrl('It broke', 'body text'))
    expect(short.origin + short.pathname).toBe('https://github.com/CyrisXD/bosun/issues/new')
    expect(short.searchParams.get('title')).toBe('It broke')
    expect(short.searchParams.get('body')).toBe('body text')

    const log = Array.from({ length: 400 }, (_, i) => `log line number ${i} with some words in it`).join('\n')
    const long = issueUrl('It broke', `### What happened\nIt broke\n\n### The end of the daemon log\n\`\`\`\n${log}\n\`\`\``)
    expect(long.length).toBeLessThanOrEqual(7500)
    const body = new URL(long).searchParams.get('body')!
    expect(body).toContain('### What happened\nIt broke')
    expect(body).toContain('log line number 399 ')
    expect(body).not.toContain('log line number 0 ')
    expect(body.endsWith('\n```')).toBe(true)
  })
})
