// Read an MCP server out of the setup text another app shows: a `claude mcp add` / `agy mcp add` /
// `codex mcp add` command, Codex TOML (also inside a `printf ... >> config.toml`), or the JSON that
// Cursor, Claude and others use. Nothing here runs the text: it is only read.

export interface PastedVar {
  name: string
  value: string
  /** It looks like a token or key, so it should go in the vault. */
  secret: boolean
}
export interface PastedServer {
  name: string
  command: string
  url: string
  headers: PastedVar[]
  env: PastedVar[]
}

const SECRET_NAME = /auth|token|key|secret|password|credential|cookie|session|bearer/i
/** Whether a header or variable looks like it holds a secret. */
export function looksSecret(name: string, value: string): boolean {
  return SECRET_NAME.test(name) || /^(bearer|basic|token)\s+\S{8,}/i.test(value)
}
const v = (name: string, value: string): PastedVar => ({ name, value, secret: looksSecret(name, value) })

/** Split shell words: quotes, backslashes and line continuations, no expansion. */
export function shellWords(text: string): string[] {
  const out: string[] = []
  let word = ''
  let has = false
  let i = 0
  const s = text.replace(/\\\r?\n/g, ' ')
  while (i < s.length) {
    const c = s[i]
    if (/\s/.test(c)) {
      if (has) out.push(word)
      word = ''
      has = false
      i++
    } else if (c === "'") {
      const end = s.indexOf("'", i + 1)
      word += s.slice(i + 1, end < 0 ? s.length : end)
      has = true
      i = end < 0 ? s.length : end + 1
    } else if (c === '"') {
      i++
      while (i < s.length && s[i] !== '"') {
        if (s[i] === '\\' && i + 1 < s.length && '"\\$`'.includes(s[i + 1])) i++
        word += s[i++]
      }
      i++
      has = true
    } else if (c === '\\' && i + 1 < s.length) {
      word += s[i + 1]
      has = true
      i += 2
    } else {
      word += c
      has = true
      i++
    }
  }
  if (has) out.push(word)
  return out
}

/** Join words back into one `sh -c` command, quoting only where needed. */
export function shellJoin(words: string[]): string {
  return words.map((w) => (/^[\w@%+=:,./~-]+$/.test(w) ? w : `'${w.replace(/'/g, `'\\''`)}'`)).join(' ')
}

const isUrl = (s: string): boolean => /^https?:\/\/\S+$/i.test(s)
function splitHeader(h: string): PastedVar | null {
  const at = h.indexOf(':')
  return at > 0 ? v(h.slice(0, at).trim(), h.slice(at + 1).trim()) : null
}
function splitEnv(e: string): PastedVar | null {
  const at = e.indexOf('=')
  return at > 0 ? v(e.slice(0, at).trim(), e.slice(at + 1)) : null
}
const blank = (): PastedServer => ({ name: '', command: '', url: '', headers: [], env: [] })

/** `<tool> mcp add [options] <name> [url | -- command args]` for Claude Code, Antigravity, Codex. */
function fromCommand(words: string[]): PastedServer | null {
  const at = words.findIndex((w, i) => w === 'mcp' && words[i + 1] === 'add')
  if (at < 0) return null
  const out = blank()
  const rest: string[] = []
  // Options that take a value; anything else starting with - is a flag.
  const valued = new Set(['--transport', '-t', '--scope', '-s', '--env', '-e', '--header', '-H', '--url', '--bearer-token-env-var', '--client-id', '--client-secret', '--callback-port'])
  let i = at + 2
  for (; i < words.length; i++) {
    const w = words[i]
    if (w === '--') {
      i++
      break
    }
    const [flag, inline] = w.startsWith('--') && w.includes('=') ? [w.slice(0, w.indexOf('=')), w.slice(w.indexOf('=') + 1)] : [w, undefined]
    if (valued.has(flag)) {
      const value = inline ?? words[++i] ?? ''
      if (flag === '--header' || flag === '-H') {
        const h = splitHeader(value)
        if (h) out.headers.push(h)
      } else if (flag === '--env' || flag === '-e') {
        const e = splitEnv(value)
        if (e) out.env.push(e)
      } else if (flag === '--url') out.url = value
    } else if (w.startsWith('-') && rest.length < 2) {
      // a flag with no value, such as --json
    } else {
      rest.push(w)
      // After the name and a URL, or once a command starts, the rest belongs to it.
      if (rest.length === 2 && !isUrl(w)) {
        rest.push(...words.slice(i + 1))
        i = words.length
        break
      }
    }
  }
  out.name = rest[0] ?? ''
  const after = [...rest.slice(1), ...words.slice(i)]
  if (!out.url && after.length === 1 && isUrl(after[0])) out.url = after[0]
  else if (!out.url && after.length) out.command = shellJoin(after)
  return out.name || out.url || out.command ? out : null
}

/** One server's JSON, in any of the shapes apps use. */
function fromJsonServer(name: string, o: Record<string, unknown>): PastedServer {
  const out = blank()
  out.name = name
  const url = o.url ?? o.serverUrl ?? o.httpUrl
  if (typeof url === 'string') out.url = url
  if (typeof o.command === 'string') {
    const args = Array.isArray(o.args) ? o.args.map(String) : []
    out.command = shellJoin([o.command, ...args])
  }
  const pairs = (x: unknown): [string, string][] =>
    x && typeof x === 'object' && !Array.isArray(x) ? Object.entries(x as Record<string, unknown>).map(([k, val]) => [k, String(val)]) : []
  out.headers = pairs(o.headers ?? o.http_headers).map(([k, val]) => v(k, val))
  out.env = pairs(o.env).map(([k, val]) => v(k, val))
  return out
}
const isServer = (o: unknown): o is Record<string, unknown> =>
  !!o && typeof o === 'object' && ['url', 'serverUrl', 'httpUrl', 'command'].some((k) => typeof (o as Record<string, unknown>)[k] === 'string')

function fromJson(text: string): PastedServer | null {
  let o: unknown
  try {
    o = JSON.parse(text)
  } catch {
    try {
      // A fragment such as `"nurb": { ... }` copied out of a bigger file.
      o = JSON.parse(`{${text.replace(/,\s*$/, '')}}`)
    } catch {
      return null
    }
  }
  if (!o || typeof o !== 'object') return null
  const rec = o as Record<string, unknown>
  if (isServer(rec)) return fromJsonServer('', rec)
  for (const key of ['mcpServers', 'servers', 'mcp_servers', 'mcp']) {
    const inner = rec[key]
    if (inner && typeof inner === 'object') {
      const first = Object.entries(inner as Record<string, unknown>).find(([, s]) => isServer(s))
      if (first) return fromJsonServer(first[0], first[1] as Record<string, unknown>)
    }
  }
  const first = Object.entries(rec).find(([, s]) => isServer(s))
  return first ? fromJsonServer(first[0], first[1] as Record<string, unknown>) : null
}

/** A TOML string, array or inline table: only the small part Codex's MCP config uses. */
function tomlValue(s: string): unknown {
  s = s.trim()
  if (s.startsWith('"')) return JSON.parse(s.match(/^"(?:[^"\\]|\\.)*"/)?.[0] ?? '""')
  if (s.startsWith("'")) return s.slice(1, s.indexOf("'", 1))
  if (s.startsWith('[')) {
    const items: unknown[] = []
    for (const m of s.slice(1).matchAll(/"((?:[^"\\]|\\.)*)"|'([^']*)'/g)) items.push(m[1] !== undefined ? JSON.parse(`"${m[1]}"`) : m[2])
    return items
  }
  if (s.startsWith('{')) {
    const table: Record<string, unknown> = {}
    for (const m of s.matchAll(/("(?:[^"\\]|\\.)*"|[\w-]+)\s*=\s*("(?:[^"\\]|\\.)*"|'[^']*')/g)) {
      table[m[1].startsWith('"') ? JSON.parse(m[1]) : m[1]] = tomlValue(m[2])
    }
    return table
  }
  return s.split(/\s+#/)[0]
}

function fromToml(text: string): PastedServer | null {
  const head = text.match(/\[\s*mcp_servers\.("[^"]+"|[\w-]+)\s*\]/)
  if (!head) return null
  const name = head[1].replace(/^"|"$/g, '')
  const o: Record<string, unknown> = {}
  let table = ''
  for (const line of text.slice((head.index ?? 0) + head[0].length).split(/\r?\n/)) {
    const sub = line.match(/^\s*\[\s*mcp_servers\.(?:"[^"]+"|[\w-]+)\.(\w+)\s*\]/)
    if (sub) {
      table = sub[1]
      o[table] = {}
      continue
    }
    if (/^\s*\[/.test(line)) break
    const kv = line.match(/^\s*("[^"]+"|[\w-]+)\s*=\s*(.+)$/)
    if (!kv) continue
    const key = kv[1].replace(/^"|"$/g, '')
    if (table) (o[table] as Record<string, unknown>)[key] = tomlValue(kv[2])
    else o[key] = tomlValue(kv[2])
  }
  const out = fromJsonServer(name, o)
  // Codex can also read the bearer token from a variable it names.
  if (typeof o.bearer_token === 'string') out.headers.push(v('Authorization', `Bearer ${o.bearer_token}`))
  return out
}

/** `printf '...' >> ~/.codex/config.toml` or `echo '...'`: the text it would write. */
function unwrapPrintf(text: string): string {
  const words = shellWords(text.trim())
  const at = words.findIndex((w) => w === 'printf' || w === 'echo')
  if (at < 0) return text
  const args = words.slice(at + 1).filter((w) => !w.startsWith('-'))
  const body = args[0] ?? ''
  return body.replace(/\\n/g, '\n').replace(/\\t/g, '\t').replace(/\\"/g, '"').replace(/\\\\/g, '\\')
}

/** The server a pasted setup text describes, or null when it is none of the shapes we know. */
export function parseMcpSetup(text: string): PastedServer | null {
  const t = text.trim()
  if (!t) return null
  if (isUrl(t)) return { ...blank(), url: t }
  if (t.startsWith('{') || t.startsWith('"')) {
    const json = fromJson(t)
    if (json) return json
  }
  const toml = fromToml(/^(printf|echo)\s/.test(t) ? unwrapPrintf(t) : t)
  if (toml) return toml
  const words = shellWords(t)
  return fromCommand(words) ?? fromJson(t)
}
