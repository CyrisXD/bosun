<script setup lang="ts">
// One browser pane's page: Electron's <webview>, a guest with nothing of the app's. It follows
// the pane (loads what it is pointed at), tells the host where the owner went in it, and carries
// out what a bot's tools ask of the page.
import type { PaneRequest } from '@bosun/client'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { type LivePane, isFront, partitionFor, servePane, slot, toHost, toLoad } from '../lib/pane'
import { DESKTOP_AGENT, PHONE_AGENT, PHONE_BELOW, isLocalSite } from '../lib/paneDevice'
import { APP_DEVICE, hostOwn, ownName } from '../lib/paneUrl'
import type { HostConn } from '../store'

/** The parts of Electron's <webview> used here. */
interface Web extends HTMLElement {
  loadURL(url: string): Promise<void>
  getURL(): string
  getTitle(): string
  reload(): void
  stop(): void
  goBack(): void
  goForward(): void
  canGoBack(): boolean
  canGoForward(): boolean
  executeJavaScript(code: string, userGesture?: boolean): Promise<unknown>
  insertText(text: string): Promise<void>
  getWebContentsId(): number
  setUserAgent(agent: string): void
}

const props = defineProps<{ entry: LivePane; host: HostConn }>()
const web = ref<Web>()
/** What the element starts on. Later pages are loaded by hand, so this never changes. */
const first = toLoad(props.host, props.entry.pane.src)
let ready = false
let waiting = ''

// Narrow, the pane is a phone to the sites in it: a site that picks its layout by the device it
// is asked by (not only by the width, which every page sees anyway) sends its phone page. The
// width counts once the owner lets go of the panel's edge, and only while the pane is in view.
const shownWidth = computed(() => (slot.key === props.entry.key && !slot.dragging ? slot.w : 0))
// A new page starts as wide as the Browser tab is now (every tab of it has that width), even
// before it is placed there.
const phoneNow = ref(slot.tabW > 0 && slot.tabW < PHONE_BELOW)
/** The device the page in it was loaded as. */
let loadedAsPhone = phoneNow.value
const firstAgent = phoneNow.value ? PHONE_AGENT : DESKTOP_AGENT
let reportTimer = 0

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms))
async function until(done: () => boolean, ms: number): Promise<boolean> {
  const end = Date.now() + ms
  while (!done()) {
    if (Date.now() > end) return false
    await sleep(50)
  }
  return true
}

/** A page's site, as the page itself names it. A page that is nowhere has "null". */
function originOf(url: string): string {
  try {
    return new URL(url).origin
  } catch {
    return 'null'
  }
}

function go(url: string): void {
  const e = props.entry
  // Web pages only: never a file of this computer or another kind of address, whoever asks.
  if (!/^https?:\/\//i.test(url) && url !== 'about:blank') {
    e.loading = false
    e.failed = 'Only web pages (http and https) open here.'
    return
  }
  e.loading = true
  e.failed = ''
  if (!ready) return void (waiting = url)
  web.value?.loadURL(url).catch(() => {
    // The failure arrives as an event, with its reason.
  })
}

function where(): void {
  const w = web.value
  const e = props.entry
  if (!w || !ready) return
  e.url = toHost(props.host, w.getURL())
  e.title = w.getTitle()
  e.canBack = w.canGoBack()
  e.canForward = w.canGoForward()
  // The host is told, so the bot and other apps know where the page is. A tab behind is this app's own.
  if (!isFront(e)) return
  window.clearTimeout(reportTimer)
  reportTimer = window.setTimeout(() => {
    // Checked again: another tab may have come to the front in the meantime.
    if (isFront(e) && /^https?:/.test(e.url)) void props.host.client.call('pane.report', { bot_id: e.botId, url: e.url, title: e.title }).catch(() => {})
  }, 250)
}

interface WebEvent extends Event {
  isMainFrame?: boolean
  isInPlace?: boolean
  errorCode?: number
  errorDescription?: string
  level?: number | string
  message?: string
}

const on: Record<string, (e: WebEvent) => void> = {
  'dom-ready': () => {
    ready = true
    tellWall()
    if (waiting) {
      const url = waiting
      waiting = ''
      go(url)
    }
    where()
  },
  'did-start-loading': () => (props.entry.loading = true),
  'did-stop-loading': () => {
    props.entry.loading = false
    where()
  },
  'did-start-navigation': (e) => {
    if (!e.isMainFrame || e.isInPlace) return
    loadedAsPhone = phoneNow.value
    props.entry.errors = []
    props.entry.failed = ''
  },
  // -3 is a load that was replaced by another one, not a failure.
  'did-fail-load': (e) => {
    if (e.isMainFrame && e.errorCode !== -3) props.entry.failed = e.errorDescription || `error ${e.errorCode}`
  },
  'did-navigate': where,
  'did-navigate-in-page': (e) => e.isMainFrame && where(),
  'page-title-updated': where,
  'console-message': (e) => {
    if ((e.level === 3 || e.level === 'error') && e.message && props.entry.errors.length < 20) props.entry.errors.push(e.message)
  },
}

/** The text of the frames inside the page (an embedded document, such as a claude.ai artifact),
 * each under its address. A frame on this computer is left out, as the page itself would be. */
async function frameText(w: Web): Promise<string> {
  const frames = await window.bosunShell.paneFrames(w.getWebContentsId()).catch(() => [])
  // A page an agent wrote itself (a project file, its dev server) could frame any site to have
  // it read here with the pane's sign-ins: of such a page, only its own frames are read.
  const own = hostOwn(props.host, w.getURL())
  return frames
    .filter((f) => !own || hostOwn(props.host, f.url))
    .filter((f) => !originOf(toHost(props.host, f.url)).includes(APP_DEVICE))
    .map((f) => `--- Frame: ${toHost(props.host, f.url)} ---\n${f.text.trim()}`)
    .join('\n\n')
}

/** What a bot's tool asked of this page. */
async function carryOut(r: PaneRequest): Promise<unknown> {
  const w = web.value
  const e = props.entry
  if (!w) throw new Error('The browser pane is closed.')
  if (r.kind === 'load') {
    // The page this request is about may still be on its way here.
    await until(() => e.shownRev >= Number(r.arg) && ready && !e.loading, 30_000)
    // A moment for the page's own scripts to draw, or to fail.
    await sleep(300)
    // A page on this computer is not the host's to read (see paneUrl): only where it is, is told.
    const mine = (): boolean => originOf(toHost(props.host, w.getURL())).includes(APP_DEVICE)
    const top = e.failed || mine() ? '' : String(await w.executeJavaScript("document.body ? document.body.innerText : ''").catch(() => ''))
    const frames = e.failed || mine() ? '' : await frameText(w)
    const text = [top.trim(), frames].filter(Boolean).join('\n\n')
    if (mine()) return { url: toHost(props.host, w.getURL()), title: '', text: '', failed: '', errors: [] }
    return { url: toHost(props.host, w.getURL()), title: w.getTitle(), text, failed: e.failed, errors: [...e.errors] }
  }
  await until(() => ready, 10_000)
  if (r.kind === 'where') return toHost(props.host, w.getURL())
  // The rest is for the site the host just checked, and no other: the page may have moved on
  // since. `at` is that page's address, as the host knows it.
  const asked = JSON.parse(r.arg) as { at: string; script?: string }
  const site = originOf(toLoad(props.host, asked.at))
  const gone = (): Error => new Error(`moved:${toHost(props.host, w.getURL())}`)
  // A page on this computer is not another machine's host to run scripts in or look at.
  const onDevice = (): boolean => !props.host.local && originOf(toHost(props.host, w.getURL())).includes(APP_DEVICE)
  if (onDevice() || (!props.host.local && asked.at.includes(APP_DEVICE))) {
    throw new Error("That page is on the owner's computer, not this host's: it can't be read or used from here.")
  }
  switch (r.kind) {
    case 'eval': {
      // Tested in the page, in the same step as the script runs.
      const guarded = `(() => { if (location.origin !== ${JSON.stringify(site)}) return { moved: true }; return { value: (${asked.script ?? 'null'}) } })()`
      const out = (await w.executeJavaScript(guarded, true)) as { moved?: boolean; value?: unknown }
      if (!out || out.moved) throw gone()
      return out.value ?? null
    }
    case 'frames': {
      if (originOf(w.getURL()) !== site) throw gone()
      const text = await frameText(w)
      if (originOf(w.getURL()) !== site) throw gone()
      return text
    }
    case 'shot': {
      if (originOf(w.getURL()) !== site) throw gone()
      const png = await window.bosunShell.paneShot(w.getWebContentsId())
      if (originOf(w.getURL()) !== site) throw gone()
      if (!png) throw new Error('The picture could not be taken.')
      return png
    }
    default:
      throw new Error(`The browser pane cannot do "${r.kind}".`)
  }
}

// The pane crossed the phone width: later pages load as the other device. The page in it loads
// again when it does not fit (a desktop page squeezed until it scrolls sideways) or is a phone page
// in a wide pane. A page on this machine (a project's file, a dev server) is left as it is:
// reloading would lose its state, and its own CSS decides its layout.
watch(shownWidth, async (width) => {
  const w = web.value
  if (!width || !w) return
  const phone = width < PHONE_BELOW
  if (phone === phoneNow.value) return
  phoneNow.value = phone
  w.setUserAgent(phone ? PHONE_AGENT : DESKTOP_AGENT)
  if (!ready || props.entry.failed) return
  const url = w.getURL()
  if (!/^https?:/.test(url) || isLocalSite(toHost(props.host, url), APP_DEVICE)) return
  const reload = props.entry.loading
    ? loadedAsPhone !== phone
    : phone
    ? await w.executeJavaScript('document.documentElement.scrollWidth > innerWidth + 8').then(Boolean, () => false)
    : loadedAsPhone
  if (reload && phoneNow.value === phone) w.reload()
})

// A walled agent's own pages (project files, its dev server) reach nothing but themselves: the
// main process holds them to it, so a page it wrote is no road around its wall.
const walled = computed(() => !!props.host.bots.find((b) => b.id === props.entry.botId)?.settings.isolation)
function tellWall(): void {
  const w = web.value
  if (w && ready) void window.bosunShell.paneWall(w.getWebContentsId(), walled.value ? ownName(props.host) : null)
}
watch(walled, tellWall)

// Pointed at a new page (by the owner or the bot): load it.
watch(
  () => props.entry.pane.rev,
  (rev) => {
    // A tab brought to the front takes the revision without loading.
    if (rev === props.entry.shownRev) return
    props.entry.shownRev = rev
    go(toLoad(props.host, props.entry.pane.src))
  },
)

onMounted(() => {
  const w = web.value
  if (!w) return
  for (const [name, heard] of Object.entries(on)) w.addEventListener(name, heard as EventListener)
  servePane(props.entry.key, {
    carryOut,
    back: () => w.goBack(),
    forward: () => w.goForward(),
    reload: () => (props.entry.loading ? w.stop() : w.reload()),
  })
})
onBeforeUnmount(() => {
  window.clearTimeout(reportTimer)
  servePane(props.entry.key, null)
})
</script>

<template>
  <webview ref="web" :src="first" :partition="partitionFor(host)" :useragent="firstAgent" class="size-full bg-white" :data-device="phoneNow ? 'phone' : 'desktop'" />
</template>
