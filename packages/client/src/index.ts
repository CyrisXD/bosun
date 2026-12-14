export * from './client'
export * from './chat'
export { isOldPairLink, parsePairLink } from './pair'
export type * from './generated/proto'
export { METHODS } from './generated/methods'
export { methodsInStep } from './methods'
export type { Attachment, FileScope, GitScope, Loose, Method, Methods, Params, Result, ServerChoice, UsageRange } from './methods'

/** Wire protocol version this client speaks. Must match `bosun_proto::PROTOCOL_VERSION`. */
export const PROTOCOL_VERSION = 1
