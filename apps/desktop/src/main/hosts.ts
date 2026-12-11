// Remote hosts the owner added. Kept in the app's own data folder, readable by the owner only:
// each entry holds that host's token.
import { chmodSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

export interface SavedHost {
  key: string
  url: string
  token: string
}

function clean(list: unknown): SavedHost[] {
  if (!Array.isArray(list)) return []
  return list
    .filter((h): h is SavedHost => !!h && typeof h.key === 'string' && typeof h.token === 'string' && typeof h.url === 'string' && /^wss?:\/\//.test(h.url))
    .map(({ key, url, token }) => ({ key, url, token }))
}

export function loadHosts(dir: string): SavedHost[] {
  try {
    return clean(JSON.parse(readFileSync(join(dir, 'hosts.json'), 'utf8')))
  } catch {
    return []
  }
}

export function saveHosts(dir: string, list: unknown): void {
  const file = join(dir, 'hosts.json')
  writeFileSync(file, JSON.stringify(clean(list), null, 2), { mode: 0o600 })
  chmodSync(file, 0o600)
}
