// Shortcuts as this system writes them. They are written the Mac's way in the source ("⌘⇧S");
// elsewhere the same keys read "Ctrl+Shift+S".

const MAC = window.bosunShell.platform === 'darwin'

/** The key held with a letter: "⌘" on a Mac, "Ctrl" elsewhere. */
export const MOD = MAC ? '⌘' : 'Ctrl'

/** A shortcut for a hint or a tooltip: `keys('⌘⇧S')`. */
export function keys(mac: string, isMac = MAC): string {
  if (isMac) return mac
  return mac.replace(/⌘/g, 'Ctrl+').replace(/⇧/g, 'Shift+').replace(/⌥/g, 'Alt+').replace(/↩/g, 'Enter')
}
