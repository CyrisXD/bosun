// A QR code as an SVG path: one square per dark module, on a grid with a quiet zone around it.
import qrcode from 'qrcode-generator'

export interface Qr {
  /** Modules per side, quiet zone included. */
  size: number
  path: string
}

export function qr(text: string, quiet = 4): Qr {
  const code = qrcode(0, 'M')
  code.addData(text)
  code.make()
  const n = code.getModuleCount()
  let path = ''
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      if (!code.isDark(y, x)) continue
      // Join a run of dark modules in a row into one rectangle.
      let run = 1
      while (x + run < n && code.isDark(y, x + run)) run++
      path += `M${x + quiet} ${y + quiet}h${run}v1h-${run}z`
      x += run - 1
    }
  }
  return { size: n + quiet * 2, path }
}
