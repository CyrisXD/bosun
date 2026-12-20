// Addresses of the browser pane, three ways: as the host knows a page (`localhost` is the host's
// own machine), as this app's browser loads it, and as the owner reads it.

/** The part of a host connection that matters here. */
export interface PaneHost {
  /** The host is this computer's own daemon. */
  local: boolean
  /** Its RPC address, `ws://…/rpc`. */
  url: string
}

/** How this computer's own `localhost` is named to a host on another machine, which must not take it for its own. */
export const APP_DEVICE = 'owner-device.invalid'

const httpBase = (host: PaneHost): string => host.url.replace(/^ws/, 'http').replace(/\/rpc$/, '')

/** A name for the computer the browser runs on, in any of its spellings. */
export function isLoop(name: string): boolean {
  const n = name.toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '')
  return n === 'localhost' || n.endsWith('.localhost') || n === '::1' || n === '::' || n === '0.0.0.0' || /^127(\.\d+){3}$/.test(n) || /^::ffff:(127\.|7f)/.test(n)
}

/** A page the host's own agents can write: one on the host's machine (a project file, a dev server). */
export function hostOwn(host: PaneHost, url: string): boolean {
  try {
    const name = new URL(url).hostname
    return host.local ? isLoop(name) : name === new URL(httpBase(host)).hostname
  } catch {
    return false
  }
}

/** The name of the machine a host's own pages come from, for the main process: '' for this computer. */
export function ownName(host: PaneHost): string {
  if (host.local) return ''
  try {
    return new URL(httpBase(host)).hostname
  } catch {
    return ''
  }
}

/** What the browser loads for a pane's `src`. On another machine's host, its `localhost` is that machine. */
export function toLoad(host: PaneHost, src: string): string {
  if (src.startsWith('/')) return httpBase(host) + src
  if (host.local) return src
  try {
    const u = new URL(src)
    if (u.hostname === APP_DEVICE) {
      u.hostname = 'localhost'
      return u.toString()
    }
    if (isLoop(u.hostname)) {
      u.hostname = new URL(httpBase(host)).hostname
      return u.toString()
    }
  } catch {
    // Not an address: the browser will say so.
  }
  return src
}

/** The browser's address as the host knows it: the reverse of `toLoad`. */
export function toHost(host: PaneHost, actual: string): string {
  if (host.local) return actual
  try {
    const u = new URL(actual)
    const base = new URL(httpBase(host))
    // A page on this computer is not one of the host's: the host is told so, and its bots get
    // nothing of it. When the host is reached through a port of this computer (a tunnel), only
    // that one port is the host's.
    if (isLoop(u.hostname) && (!isLoop(base.hostname) || u.port !== base.port)) {
      u.hostname = APP_DEVICE
      return u.toString()
    }
    if (u.hostname === base.hostname) {
      u.hostname = 'localhost'
      return u.toString()
    }
  } catch {
    // As it is.
  }
  return actual
}

/** A project file's address as the host names it (`localhost`), put back to how it is loaded. */
function filesAsLoaded(host: PaneHost, url: string): string {
  try {
    const u = new URL(url)
    const base = new URL(httpBase(host))
    if (!host.local && isLoop(u.hostname) && u.port === base.port && u.pathname.startsWith('/files/')) return toLoad(host, url)
  } catch {
    // As it is.
  }
  return url
}

/** An address as the owner reads it: a project file by its path, anything else as it is. */
export function shown(host: PaneHost, url: string): string {
  try {
    const u = new URL(url)
    if (u.hostname === APP_DEVICE) {
      u.hostname = 'localhost'
      return `${u.toString()} (this computer)`
    }
  } catch {
    // As it is.
  }
  const files = `${httpBase(host)}/files/`
  url = filesAsLoaded(host, url)
  if (url.startsWith(files)) {
    const rest = url.slice(files.length)
    const path = rest.slice(rest.indexOf('/') + 1)
    try {
      return decodeURIComponent(path)
    } catch {
      return path
    }
  }
  return url.replace(/^http:\/\/(localhost|127\.0\.0\.1)(?=[:/])/, '$1').replace(/^localhost(:\d+)\/$/, 'localhost$1')
}
