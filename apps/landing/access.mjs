// Checks the Cloudflare Access token on admin requests. Access already stops anyone else at the
// edge; this second check means a request that reaches the server some other way (straight at the
// host, skipping Cloudflare) still gets nothing.
import { createPublicKey, verify } from 'node:crypto'

const b64 = (s) => Buffer.from(s, 'base64url')

/** keys(): resolves to a JWKS `{keys: [...]}`. Cached for 10 minutes; refetched on an unknown kid. */
export function accessVerifier({ team, aud, keys = defaultKeys(team), now = () => Date.now() }) {
  let cache = null
  let at = 0
  // An unknown key id forces a refetch at most once a minute, so made-up ids cannot hammer the
  // certs endpoint.
  const load = async (force) => {
    if (!cache || (force && now() - at > 60 * 1000) || now() - at > 10 * 60 * 1000) {
      const set = await keys()
      cache = new Map(set.keys.map((k) => [k.kid, createPublicKey({ key: k, format: 'jwk' })]))
      at = now()
    }
    return cache
  }

  /** The signed-in email, or null. Never throws. */
  return async (token) => {
    try {
      if (typeof token !== 'string' || token.length > 8192) return null
      const [h, p, s] = token.split('.')
      if (!h || !p || !s) return null
      const head = JSON.parse(b64(h).toString())
      if (head.alg !== 'RS256' || typeof head.kid !== 'string') return null
      let key = (await load(false)).get(head.kid)
      if (!key) key = (await load(true)).get(head.kid)
      if (!key) return null
      if (!verify('RSA-SHA256', Buffer.from(`${h}.${p}`), key, b64(s))) return null
      const claims = JSON.parse(b64(p).toString())
      const t = now() / 1000
      const auds = Array.isArray(claims.aud) ? claims.aud : [claims.aud]
      if (!auds.includes(aud)) return null
      if (claims.iss !== `https://${team}`) return null
      if (typeof claims.exp !== 'number' || claims.exp < t - 30) return null
      if (typeof claims.nbf === 'number' && claims.nbf > t + 30) return null
      return typeof claims.email === 'string' ? claims.email : 'service'
    } catch {
      return null
    }
  }
}

function defaultKeys(team) {
  return async () => {
    const res = await fetch(`https://${team}/cdn-cgi/access/certs`, { signal: AbortSignal.timeout(5000) })
    if (!res.ok) throw new Error(`certs ${res.status}`)
    return res.json()
  }
}
