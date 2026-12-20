// A problem report the owner sends themself. Nothing leaves the computer by itself: the app drafts
// the text (version, system, what happened, the end of the daemon's log with secrets and paths
// taken out), the owner reads and edits it, and only then it opens as a new GitHub issue in
// their browser.
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

export const ISSUES = 'https://github.com/CyrisXD/bosun/issues/new'
/** GitHub refuses a longer address. */
const MAX_URL = 7500
const LOG_LINES = 40
const LINE = 300

/** A long run of letters and slashes is a path when its parts are short names, and a secret otherwise. */
const looksLikePath = (m: string): boolean => m.includes('/') && !/[+=]/.test(m) && m.split('/').every((part) => part.length < 24)

/** Take out what should not be in a public issue: home paths, addresses, secrets, anything long and opaque. */
export function redact(text: string, home: string): string {
  let t = text
  if (home.length > 1) t = t.split(home).join('~')
  return (
    t
      // Any other person's home folder.
      .replace(/(\/(?:Users|home)\/)[^/\s"']+/g, '$1…')
      .replace(/\b([A-Za-z]:\\Users\\)[^\\\s"']+/g, '$1…')
      // Sign-in parts and query strings of addresses.
      .replace(/(\b[a-z][a-z0-9+.-]*:\/\/)[^/\s@"']+@/gi, '$1')
      .replace(/(\b[a-z][a-z0-9+.-]*:\/\/[^\s?"']+)\?[^\s"']*/gi, '$1?[removed]')
      // Named secrets: `token=…`, `"api_key": "…"`, `Authorization: Bearer …`.
      .replace(/\b(bearer|basic)\s+[^\s"',;]+/gi, '$1 [removed]')
      .replace(/((?:token|secret|password|passwd|api[_-]?key|authorization|cookie|credential)[a-z_-]*["']?\s*[:=]\s*["']?)(?!\[removed\]|bearer\b|basic\b)[^\s"',;]+/gi, '$1[removed]')
      // Keys by their shape, then anything long and opaque (keys, tokens, ids).
      .replace(/\b(?:sk|pk|rk)-[A-Za-z0-9_-]{8,}|\bgh[pousr]_[A-Za-z0-9]{16,}|\bxox[abprs]-[A-Za-z0-9-]{8,}|\beyJ[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]+){0,2}/g, '[removed]')
      .replace(/[A-Za-z0-9+/_-]{32,}={0,2}/g, (m) => (looksLikePath(m) ? m : '[removed]'))
      .replace(/[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+/g, '[email]')
      // Addresses of other machines. This computer's own stay: they say where a call went.
      .replace(/\b(?!127\.|0\.0\.0\.0)(?:\d{1,3}\.){3}\d{1,3}\b/g, '[address]')
  )
}

/** The last lines of a log, each cut to a readable length. '' when there is none. */
export function logTail(file: string, lines = LOG_LINES): string {
  try {
    return readFileSync(file, 'utf8')
      .split('\n')
      .filter((l) => l.trim())
      .slice(-lines)
      .map((l) => (l.length > LINE ? `${l.slice(0, LINE)}…` : l))
      .join('\n')
  } catch {
    return ''
  }
}

export interface ReportInput {
  /** What went wrong, as the app saw it. */
  what: string
  version: string
  /** The running daemon's version, when it differs or is known. */
  daemon?: string
  os: string
  arch: string
  /** The Bosun home whose log is quoted, and the person's home folder (to take out of paths). */
  bosunHome: string
  userHome: string
  /** Where Electron keeps crash dumps. They stay on the computer; the report only names the folder. */
  dumps?: string
}

export interface ReportDraft {
  title: string
  body: string
}

export function buildReport(r: ReportInput): ReportDraft {
  const clean = (s: string): string => redact(s, r.userHome)
  const what = clean(r.what.trim())
  const log = clean(logTail(join(r.bosunHome, 'logs', 'bosund.log')))
  const first = what.split('\n')[0] ?? ''
  const body = [
    '### What happened',
    what || '(say what you were doing and what went wrong)',
    '',
    '### What I was doing',
    '',
    '',
    '### Bosun',
    `- App: ${r.version}${r.daemon && r.daemon !== r.version ? ` (daemon ${r.daemon})` : ''}`,
    `- System: ${r.os} ${r.arch}`,
    ...(r.dumps ? [`- Crash dumps, if any, are on my computer in \`${clean(r.dumps)}\` (not attached).`] : []),
    '',
    '### The end of the daemon log',
    log ? `\`\`\`\n${log}\n\`\`\`` : '(no log)',
  ].join('\n')
  return { title: first ? (first.length > 80 ? `${first.slice(0, 79)}…` : first) : '', body }
}

/** The address that opens a new issue with this text. A text too long for an address loses its oldest log lines. */
export function issueUrl(title: string, body: string): string {
  const make = (b: string): string => `${ISSUES}?${new URLSearchParams({ title, body: b, labels: 'bug' }).toString()}`
  let b = body
  let url = make(b)
  while (url.length > MAX_URL) {
    const fence = b.indexOf('```\n')
    const next = fence < 0 ? -1 : b.indexOf('\n', fence + 4)
    const end = b.lastIndexOf('\n```')
    // No log line left to drop: cut the end.
    if (fence < 0 || next < 0 || next >= end) b = b.slice(0, Math.max(0, b.length - (url.length - MAX_URL) - 40)) + '\n(cut)'
    else b = b.slice(0, fence + 4) + b.slice(next + 1)
    url = make(b)
    if (b.length < 50) break
  }
  return url
}
