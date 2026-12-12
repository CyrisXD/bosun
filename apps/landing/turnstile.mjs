// Checks a Cloudflare Turnstile token with siteverify. Fails closed: no answer means no sign-up.
export function turnstileVerifier({ secret, hostname, fetchImpl = fetch }) {
  /** 'ok', 'failed' (the visitor did not pass) or 'unavailable' (could not ask Cloudflare). */
  return async (token, ip) => {
    if (typeof token !== 'string' || token.length < 10 || token.length > 3000) return 'failed'
    try {
      const body = new URLSearchParams({ secret, response: token })
      if (ip && ip !== '?') body.set('remoteip', ip)
      const res = await fetchImpl('https://challenges.cloudflare.com/turnstile/v0/siteverify', {
        method: 'POST',
        body,
        signal: AbortSignal.timeout(5000),
      })
      if (!res.ok) return 'unavailable'
      const out = await res.json()
      return out.success === true && out.hostname === hostname && (out.action ?? 'signup') === 'signup' ? 'ok' : 'failed'
    } catch {
      return 'unavailable'
    }
  }
}
