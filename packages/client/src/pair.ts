/** A pairing link is `bosun://pair/<host:port>#<token>`. Must match `bosun_proto::parse_pair_link`. */
export function parsePairLink(link: string): { url: string; token: string } | null {
  const m = /^bosun:\/\/pair\/([A-Za-z0-9.\-:[\]]+)#([A-Za-z0-9]{16,})$/.exec(link.trim())
  return m ? { url: `ws://${m[1]}/rpc`, token: m[2]! } : null
}
