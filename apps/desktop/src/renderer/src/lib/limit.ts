import { resetsAt } from '@bosun/ui'

/** What a bot waiting out a usage limit says where its status shows. */
export function limitLine(resets: number | null | undefined): string {
  return resets ? `Waiting for the limit · resets ${resetsAt(resets)}` : 'Waiting for the limit'
}
