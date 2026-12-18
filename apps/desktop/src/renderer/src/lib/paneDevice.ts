// The device the browser pane is to the sites in it. Wide, it is this computer's browser; narrow,
// a phone: Chrome on Android, the same engine as the pane's own, so sites that pick their layout by
// the device send their phone pages. The main process sets the "mobile" client hints to match.

/** Narrower than this, the pane is a phone. */
export const PHONE_BELOW = 640

/** The pane's own browser, as every page in a desktop-wide pane sees it. */
export const DESKTOP_AGENT = navigator.userAgent

const chrome = /Chrome\/([\d.]+)/.exec(navigator.userAgent)?.[1] ?? '140.0.0.0'
/** Chrome on an Android phone. Its version is the pane's own engine's, by major number only, as Chrome sends it. */
export const PHONE_AGENT = `Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${chrome.split('.')[0]}.0.0.0 Mobile Safari/537.36`

/** A page on the machine the pane belongs to: this computer, or the app's name for it on a host. */
export function isLocalSite(url: string, appDevice: string): boolean {
  try {
    const host = new URL(url).hostname.replace(/^\[|\]$/g, '')
    return host === 'localhost' || host === '127.0.0.1' || host === '::1' || host.endsWith('.localhost') || url.includes(appDevice)
  } catch {
    return false
  }
}
