import { describe, expect, it } from 'vitest'
import { parseMcpSetup, shellJoin, shellWords } from './mcpPaste'

const URL = 'http://127.0.0.1:7373/mcp'
const TOKEN = 'nurb_live_FAKE0123456789abcdef'
const auth = { name: 'Authorization', value: `Bearer ${TOKEN}`, secret: true }

describe('parseMcpSetup', () => {
  it('reads claude mcp add with a header', () => {
    const s = parseMcpSetup(`claude mcp add --transport http --scope user nurb ${URL} --header "Authorization: Bearer ${TOKEN}"`)
    expect(s).toEqual({ name: 'nurb', url: URL, command: '', headers: [auth], env: [] })
  })

  it('reads agy mcp add, header before the name', () => {
    const s = parseMcpSetup(`agy mcp add --header "Authorization: Bearer ${TOKEN}" nurb ${URL}`)
    expect(s).toMatchObject({ name: 'nurb', url: URL, headers: [auth] })
  })

  it('reads a command server with variables and arguments', () => {
    const s = parseMcpSetup(`claude mcp add github -e GITHUB_TOKEN=ghp_FAKE -e LOG=1 -- npx -y @modelcontextprotocol/server-github --flag "a b"`)
    expect(s).toEqual({
      name: 'github',
      url: '',
      command: "npx -y @modelcontextprotocol/server-github --flag 'a b'",
      headers: [],
      env: [
        { name: 'GITHUB_TOKEN', value: 'ghp_FAKE', secret: true },
        { name: 'LOG', value: '1', secret: false },
      ],
    })
  })

  it('reads the Codex printf into config.toml', () => {
    const text = `printf '\\n[mcp_servers.nurb]\\nurl = "${URL}"\\nhttp_headers = { Authorization = "Bearer ${TOKEN}" }\\n' >> ~/.codex/config.toml`
    expect(parseMcpSetup(text)).toMatchObject({ name: 'nurb', url: URL, headers: [auth] })
  })

  it('reads Codex TOML with a command, args and env table', () => {
    const text = `[mcp_servers.docs]\ncommand = "npx"\nargs = ["-y", "docs-mcp"]\n\n[mcp_servers.docs.env]\nAPI_KEY = "k-FAKE"\n\n[other]\nx = 1`
    expect(parseMcpSetup(text)).toEqual({
      name: 'docs',
      url: '',
      command: 'npx -y docs-mcp',
      headers: [],
      env: [{ name: 'API_KEY', value: 'k-FAKE', secret: true }],
    })
  })

  it('reads Cursor JSON, bare and inside mcpServers', () => {
    const bare = parseMcpSetup(`{"url":"${URL}","headers":{"Authorization":"Bearer ${TOKEN}"}}`)
    expect(bare).toMatchObject({ name: '', url: URL, headers: [auth] })
    const wrapped = parseMcpSetup(JSON.stringify({ mcpServers: { nurb: { url: URL, headers: { Authorization: `Bearer ${TOKEN}`, 'X-Team': 'a' } } } }))
    expect(wrapped).toMatchObject({ name: 'nurb', url: URL, headers: [auth, { name: 'X-Team', value: 'a', secret: false }] })
    const fragment = parseMcpSetup(`"nurb": { "command": "node", "args": ["server.js"], "env": { "PORT": "1" } },`)
    expect(fragment).toMatchObject({ name: 'nurb', command: 'node server.js', env: [{ name: 'PORT', value: '1', secret: false }] })
  })

  it('takes a bare URL, and gives null for other text', () => {
    expect(parseMcpSetup(URL)).toMatchObject({ url: URL, name: '' })
    expect(parseMcpSetup('hello there')).toBeNull()
    expect(parseMcpSetup('')).toBeNull()
  })
})

describe('shell words', () => {
  it('splits and joins', () => {
    expect(shellWords(`a 'b c' "d \\"e\\"" f\\ g \\\n h`)).toEqual(['a', 'b c', 'd "e"', 'f g', 'h'])
    expect(shellJoin(['echo', "it's", 'ok'])).toBe(`echo 'it'\\''s' ok`)
  })
})
