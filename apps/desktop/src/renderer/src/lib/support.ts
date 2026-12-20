/** Where people can help fund Bosun. The Support dialog shows one button per entry, in this order. */
export interface SupportLink {
  id: string
  label: string
  /** One short line under the label: what kind of giving it is. */
  note: string
  url: string
}

export const SUPPORT_LINKS: SupportLink[] = [
  { id: 'github', label: 'GitHub Sponsors', note: 'Monthly or one-off, through GitHub', url: 'https://github.com/sponsors/CyrisXD' },
  { id: 'coffee', label: 'Buy Me a Coffee', note: 'A one-off thank-you', url: 'https://buymeacoffee.com/firmvxozh' },
  { id: 'patreon', label: 'Patreon', note: 'A monthly membership', url: 'https://patreon.sudolabs.nz/' },
  { id: 'kofi', label: 'Ko-fi', note: 'One-off or monthly', url: 'https://ko-fi.com/sudo_overflow' },
]

/** Where the Feedback button sends people: new issues on Bosun's GitHub repository. */
export const FEEDBACK_URL = 'https://github.com/CyrisXD/bosun/issues/new/choose'
