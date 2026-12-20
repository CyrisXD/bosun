// Version order, as semver has it: 0.1.0-beta.1 < 0.1.0-beta.2 < 0.1.0 < 0.1.1.

/** The app's own version (apps/desktop/package.json), fixed when the app is built. */
export const APP_VERSION: string = __APP_VERSION__

/** Below zero when `a` is older than `b`, above when newer, zero when the same. */
export function compareVersions(a: string, b: string): number {
  const parse = (v: string): { core: number[]; pre: string[] } => {
    const [core = '', ...pre] = v.trim().replace(/^v/, '').split('+')[0]!.split('-')
    return { core: core.split('.').map((n) => Number(n) || 0), pre: pre.length ? pre.join('-').split('.') : [] }
  }
  const x = parse(a)
  const y = parse(b)
  for (let i = 0; i < 3; i++) {
    const d = (x.core[i] ?? 0) - (y.core[i] ?? 0)
    if (d) return d
  }
  // A version with no pre-release part is the newer one.
  if (!x.pre.length || !y.pre.length) return y.pre.length - x.pre.length
  for (let i = 0; i < Math.max(x.pre.length, y.pre.length); i++) {
    const p = x.pre[i]
    const q = y.pre[i]
    if (p === undefined) return -1
    if (q === undefined) return 1
    const [pn, qn] = [/^\d+$/.test(p), /^\d+$/.test(q)]
    const d = pn && qn ? Number(p) - Number(q) : pn ? -1 : qn ? 1 : p < q ? -1 : p > q ? 1 : 0
    if (d) return d
  }
  return 0
}
