// The Mac side of the phone trial (docs/MOBILE-TRIAL.md). It runs a test daemon with the fake
// agent and the same seeded data for both apps, tells an app what to do next, and writes down
// every timing mark an app posts.
//
//   node scripts/trial.mjs [--out DIR] [--fresh]
//
// Then, from another shell (BUNDLE is dev.bosun.mobile or dev.bosun.native):
//   curl -s -X POST localhost:4399/control -d '{"step":"pair","launch":"BUNDLE"}'   pair the app
//   curl -s -X POST localhost:4399/control -d '{"step":"cold","launch":"BUNDLE"}'   time a cold start
//   curl -s -X POST localhost:4399/control -d '{"step":"run","launch":"BUNDLE"}'    walk the measured path
//   curl -s -X POST localhost:4399/control -d '{"step":"chat","launch":"BUNDLE"}'   open Ada's chat (for a screenshot)
//   curl -s -X POST localhost:4399/control -d '{"step":"type","launch":"BUNDLE"}'   only the typing part of the path
//   curl -s localhost:4399/memory?bundle=BUNDLE                                     the app's memory now
//
// Marks land in DIR/marks.jsonl. Nothing here touches a real Bosun home, a real agent or the network.
import { execFileSync, spawn } from 'node:child_process'
import { appendFileSync, existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const ROOT = join(import.meta.dirname, '../../..')
const BIN = join(ROOT, 'target/debug')
const args = process.argv.slice(2)
const flag = (name) => (args.includes(name) ? (args[args.indexOf(name) + 1] ?? '') : '')
const out = flag('--out') || join(tmpdir(), 'bosun-trial-out')
const dir = join(tmpdir(), 'bosun-trial')
const home = join(dir, 'home')
const PORT = 7791
const COLLECT = 4399
mkdirSync(out, { recursive: true })
const log = join(out, 'marks.jsonl')
const note = (o) => appendFileSync(log, `${JSON.stringify({ at: Date.now(), ...o })}\n`)

// ---- the test daemon ----
const seeded = existsSync(join(home, 'bosun.db')) && !args.includes('--fresh')
if (!seeded) rmSync(dir, { recursive: true, force: true })
mkdirSync(dir, { recursive: true })
const daemon = spawn(join(BIN, 'bosund'), [], {
  stdio: 'ignore',
  env: {
    ...process.env,
    BOSUN_HOME: home,
    BOSUN_PORT: String(PORT),
    BOSUN_BIND: process.env.TRIAL_BIND ?? '127.0.0.1',
    BOSUN_HOST_NAME: 'Trial Mac',
    BOSUN_FAKE_HARNESS: join(BIN, 'bosun-fake-harness'),
    BOSUN_FAKE_STATE: join(dir, 'fake'),
    BOSUN_DEFAULT_HARNESS: 'fake',
    BOSUN_FAKE_SCENES: '1',
    BOSUN_VAULT_KEY: 'file',
    BOSUN_PRICE_URL: 'off',
  },
})
const stop = () => {
  daemon.kill()
  process.exit(0)
}
process.on('SIGINT', stop)
process.on('SIGTERM', stop)
for (let i = 0; i < 100 && !existsSync(join(home, 'daemon.json')); i++) await new Promise((r) => setTimeout(r, 100))
await new Promise((r) => setTimeout(r, 300))
const cli = (a) => execFileSync(join(BIN, 'bosun'), ['--home', home, ...a], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
const rpc = (method, params = {}) => JSON.parse(cli(['rpc', method, JSON.stringify(params)]))
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
async function settle(chat_id) {
  for (let i = 0; i < 200; i++) {
    const last = rpc('chat.messages', { chat_id, limit: 1 }).pop()
    if (last && last.role === 'bot' && last.status !== 'streaming') return
    await sleep(100)
  }
}

if (!seeded) {
  const bot = (name, colour, kind = 'personal') => rpc('bot.create', { name, colour, kind })
  const ada = bot('Ada', '#44e3ff')
  const long = bot('Long', '#ffb224')
  bot('Stream', '#8f7dff')
  const juno = bot('Juno', '#ff7ab6')
  const rest = [['Bo', '#3d8bff'], ['Cy', '#2fd9c4'], ['Di', '#ff5e5e'], ['Eli', '#b8e04a'], ['Fay', '#ff9a4d'], ['Gus', '#c084fc'], ['Hal', '#5fd38d'], ['Ivy', '#f5d90a']].map(([n, c]) => bot(n, c))
  const night = bot('Nightwatch', '#2fd9c4', 'automation')
  rpc('chat.seed', { chat_id: long.chat_id, count: 500, rich: true })
  for (const b of [juno, ...rest]) rpc('chat.seed', { chat_id: b.chat_id, count: 30, rich: true })
  // A real (temporary) repo for the project.
  const repo = join(dir, 'harbor')
  mkdirSync(repo, { recursive: true })
  const git = (...a) => execFileSync('git', a, { cwd: repo, stdio: 'ignore', env: { ...process.env, GIT_AUTHOR_NAME: 'Trial', GIT_AUTHOR_EMAIL: 'trial@example.com', GIT_COMMITTER_NAME: 'Trial', GIT_COMMITTER_EMAIL: 'trial@example.com' } })
  git('init', '-b', 'main')
  writeFileSync(join(repo, 'README.md'), '# Harbor\n')
  git('add', '.')
  git('commit', '-m', 'Start')
  rpc('project.add', { path: repo, name: 'Harbor', colour: '#3d8bff', hello: false })
  rpc('group.create', { name: 'Launch', bot_ids: [ada.id, juno.id] })
  rpc('item.add', { bot_id: ada.id, title: 'Renew the domain', status: 'needs_you' })
  // Ada's chat: a status report (text, table, chart, PR) and a decision card left open.
  rpc('chat.send', { chat_id: ada.chat_id, text: 'Give me a status report' })
  await settle(ada.chat_id)
  rpc('chat.send', { chat_id: ada.chat_id, text: 'Should we ship?' })
  await settle(ada.chat_id)
  rpc('chat.send', { chat_id: night.chat_id, text: '[[do:card_ask {"question":"Restart the nightly build?","options":["Restart","Leave it"]}]]' })
  await settle(night.chat_id)
  rpc('budget.set', { scope: 'bot', scope_id: ada.id, daily_usd: 2 })
  rpc('chat.send', { chat_id: juno.chat_id, text: '[[do:usage_record {"provider":"speechco","what":"speech","cost_usd":1.7}]]' })
  await settle(juno.chat_id)
}

// ---- the collector ----
let step = 'idle'
let launched = null
// The native app reads the collector's address from its environment; simctl passes on what is
// prefixed SIMCTL_CHILD_. (The Capacitor app has it built in: VITE_MEASURE_URL.)
const sim = (...a) =>
  execFileSync('xcrun', ['simctl', ...a], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, SIMCTL_CHILD_BOSUN_TRIAL_URL: `http://127.0.0.1:${COLLECT}` } })

/** The app's memory, as macOS counts it (physical footprint), with its web content processes. */
function memory(bundle) {
  const line = sim('spawn', 'booted', 'launchctl', 'list').split('\n').find((l) => l.includes(`UIKitApplication:${bundle}`))
  const pid = Number(line?.trim().split(/\s+/)[0])
  if (!pid) return { error: 'the app is not running' }
  const foot = (p) => {
    try {
      const text = execFileSync('footprint', [String(p)], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
      const m = /phys_footprint:\s+([\d.]+)\s+(KB|MB|GB)/.exec(text)
      return m ? Math.round(Number(m[1]) * { KB: 1 / 1024, MB: 1, GB: 1024 }[m[2]] * 10) / 10 : null
    } catch {
      return null
    }
  }
  const web = {}
  if (bundle === 'dev.bosun.mobile') {
    const ps = execFileSync('ps', ['-axo', 'pid=,command='], { encoding: 'utf8' })
    for (const l of ps.split('\n')) {
      const m = /^\s*(\d+)\s+.*CoreSimulator.*com\.apple\.WebKit\.(WebContent|GPU|Networking)/.exec(l)
      if (m) web[`${m[2]}:${m[1]}`] = foot(m[1])
    }
  }
  const app = foot(pid)
  const total = Math.round((Object.values(web).reduce((n, v) => n + (v ?? 0), 0) + (app ?? 0)) * 10) / 10
  return { bundle, pid, app_mb: app, web_mb: web, total_mb: total }
}

createServer((req, res) => {
  const url = new URL(req.url ?? '/', 'http://x')
  res.setHeader('Access-Control-Allow-Origin', '*')
  const send = (o) => res.end(JSON.stringify(o))
  if (req.method === 'GET' && url.pathname === '/next') {
    const plan = { step }
    // TRIAL_ADDRESS (with TRIAL_BIND) makes the link point at another address of this Mac, such
    // as its Tailscale IP, to check the app may connect there.
    if (step === 'pair') plan.link = cli(process.env.TRIAL_ADDRESS ? ['pair', process.env.TRIAL_ADDRESS] : ['pair']).trim()
    note({ event: 'next', app: url.searchParams.get('app'), step })
    // One go per launch: a later start of the app does nothing special.
    step = 'idle'
    return send(plan)
  }
  if (req.method === 'GET' && url.pathname === '/memory') {
    const m = memory(url.searchParams.get('bundle') ?? '')
    note({ event: 'memory', ...m })
    return send(m)
  }
  let body = ''
  req.on('data', (c) => (body += c))
  req.on('end', () => {
    let o = {}
    try {
      o = JSON.parse(body || '{}')
    } catch {
      return send({ error: 'not JSON' })
    }
    if (url.pathname === '/control') {
      step = o.step ?? step
      if (o.launch) {
        try {
          sim('terminate', 'booted', o.launch)
        } catch {
          // It was not running.
        }
        setTimeout(() => {
          launched = { bundle: o.launch, t0: Date.now(), step }
          sim('launch', 'booted', o.launch)
          note({ event: 'launch', ...launched })
        }, 1500)
      }
      return send({ step })
    }
    // A mark from an app.
    if (o.mark === 'home-data' && launched) {
      o.since_launch_ms = (o.wall ?? Date.now()) - launched.t0
      o.step = launched.step
      launched = null
    }
    if (o.mark === 'ten-chats') setTimeout(() => note({ event: 'memory', after: 'ten-chats', ...memory(o.app === 'native' ? 'dev.bosun.native' : 'dev.bosun.mobile') }), 2500)
    note(o)
    send({})
  })
}).listen(COLLECT, '127.0.0.1', () => {
  console.log(`trial daemon ws://127.0.0.1:${PORT} (home ${home})`)
  console.log(`collector http://127.0.0.1:${COLLECT}, marks in ${log}`)
})
