/** A pairing link is `bosun://pair/<host:port>?code=<one-time code>`. Must match `bosun_proto::parse_pair_link`. */
export function parsePairLink(link: string): { url: string; code: string } | null {
  const m = /^bosun:\/\/pair\/([A-Za-z0-9.\-:[\]]+)\?code=([A-Za-z0-9]{16,})$/.exec(link.trim())
  return m ? { url: `ws://${m[1]}/rpc`, code: m[2]! } : null
}

/** A link from before every device had its own token (`…#<token>`). Hosts refuse these now. */
export function isOldPairLink(link: string): boolean {
  return /^bosun:\/\/pair\/[A-Za-z0-9.\-:[\]]+#[A-Za-z0-9]{16,}$/.test(link.trim())
}
