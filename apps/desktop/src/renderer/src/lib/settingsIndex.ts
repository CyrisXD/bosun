// The app Settings' pages, in the order and groups the nav shows them, and an index of the
// settings on them that the search field finds by name. A row is found on its page by its
// `data-setting` key, which SettingsRow and SettingsGroup set from their label.
import { BookOpen, Bot, Cpu, KeyRound, type LucideIcon, Palette, Plug, Server, Settings2, Smartphone, Wallet, Wrench } from 'lucide-vue-next'

export interface SettingsPage {
  id: string
  label: string
  icon: LucideIcon
  /** The heading this page sits under in the nav. */
  group: string
  /** A list with its open item beside it: the page column is up to 1100 px, not 720. */
  wide?: boolean
  /** Not a page here: opens another view (Usage). */
  link?: boolean
}

export const PAGES: SettingsPage[] = [
  { id: 'general', label: 'General', icon: Settings2, group: 'App' },
  { id: 'appearance', label: 'Appearance', icon: Palette, group: 'App' },
  { id: 'skills', label: 'Skills', icon: BookOpen, group: 'Library', wide: true },
  { id: 'mcp', label: 'Connectors', icon: Plug, group: 'Library', wide: true },
  { id: 'tools', label: 'Tools', icon: Wrench, group: 'Library', wide: true },
  { id: 'harnesses', label: 'Harnesses', icon: Bot, group: 'Models' },
  { id: 'engines', label: 'Local engines', icon: Cpu, group: 'Models' },
  { id: 'vault', label: 'Vault', icon: KeyRound, group: 'Security' },
  { id: 'hosts', label: 'Hosts', icon: Server, group: 'Machines' },
  { id: 'devices', label: 'Devices', icon: Smartphone, group: 'Machines' },
  { id: 'usage', label: 'Usage and budgets', icon: Wallet, group: '', link: true },
]

/** The key a row or group is found by: its label in lower case, words joined by -. */
export function settingKey(label: string): string {
  return label.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '')
}

export interface SettingEntry {
  page: string
  label: string
  /** Other words it is found by. */
  words?: string
  /** The row's key on the page, when it is not `settingKey(label)`; `''` opens the page only. */
  anchor?: string
}

export const INDEX: SettingEntry[] = [
  { page: 'general', label: 'Show tool steps in chat', words: 'tools steps' },
  { page: 'general', label: 'Agent list', words: 'sections machines hosts combine together merge separate sidebar rail' },
  { page: 'general', label: 'Sound when an agent finishes', words: 'sound chime audio done finished notify alert' },
  { page: 'general', label: 'Ask before clearing a chat', words: 'clear confirm' },
  { page: 'general', label: 'Start Bosun at login', words: 'login startup service launch' },
  { page: 'general', label: 'Restart Bosun', words: 'restart reload relaunch reboot daemon core' },
  { page: 'general', label: 'Version', words: 'update updates about release new beta check download' },
  { page: 'general', label: 'Demo mode', words: 'sample' },
  { page: 'general', label: 'Count this install', words: 'usage telemetry analytics anonymous privacy tracking statistics ping' },
  { page: 'general', label: 'Report a problem', words: 'bug crash issue github feedback error log' },
  { page: 'general', label: 'About', words: 'licence license agpl source privacy beta github' },
  { page: 'general', label: 'Try the first run', words: 'onboarding setup welcome trial new' },
  { page: 'appearance', label: 'Theme', words: 'dark light colour color' },
  { page: 'appearance', label: 'Still faces', words: 'static animation motion blink agent faces' },
  { page: 'appearance', label: 'Chat text size', words: 'font text size bigger larger smaller zoom accessibility read', anchor: 'text-size' },
  { page: 'appearance', label: 'Chat width', words: 'wide narrow full column width accessibility' },
  { page: 'appearance', label: 'Roomy lines', words: 'line spacing height leading accessibility read' },
  { page: 'skills', label: 'Import skills', words: 'claude skills folder zip github', anchor: '' },
  { page: 'mcp', label: 'Add a connector', words: 'connectors mcp server paste sign in oauth linear notion github apps integrations', anchor: '' },
  { page: 'tools', label: 'Image generation', words: 'flux images pictures mflux' },
  { page: 'tools', label: 'iOS Simulator', words: 'iphone ipad xcode' },
  { page: 'tools', label: 'Android Emulator', words: 'android' },
  { page: 'harnesses', label: 'Harnesses', words: 'agents coding claude code codex pi install update sign in accounts' },
  { page: 'harnesses', label: 'Model providers', words: 'openrouter api key anthropic openai compatible sources' },
  { page: 'engines', label: 'Local engines', words: 'local models ollama lm studio splash this mac sources' },
  { page: 'vault', label: 'Vault entries', words: 'secrets api keys logins passwords cookies 2fa', anchor: '' },
  { page: 'hosts', label: 'Add a host', words: 'machines remote pairing link', anchor: '' },
  { page: 'devices', label: 'Devices paired with this computer', words: 'phone revoke' },
  { page: 'devices', label: 'What paired devices may do', words: 'shell terminal allow phone' },
  { page: 'devices', label: 'Pair a phone or another computer', words: 'qr code tailscale pairing' },
  { page: 'usage', label: 'Usage and budgets', words: 'cost spend money', anchor: '' },
]

/** Pages and settings whose name (or other words) has every word typed, pages first. */
export function searchSettings(query: string): { page: SettingsPage; entry: SettingEntry | null }[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return []
  const hit = (text: string): boolean => words.every((w) => text.toLowerCase().includes(w))
  const pages = PAGES.filter((p) => hit(`${p.label} ${p.group}`)).map((page) => ({ page, entry: null }))
  // The iOS Simulator is only on a Mac.
  const mac = typeof window === 'undefined' || window.bosunShell?.platform === 'darwin'
  const rows = INDEX.filter((e) => (mac || e.label !== 'iOS Simulator') && hit(`${e.label} ${e.words ?? ''}`)).flatMap((entry) => {
    const page = PAGES.find((p) => p.id === entry.page)
    return page ? [{ page, entry }] : []
  })
  return [...pages, ...rows]
}
