import type { Attachment } from '@bosun/client'

/** What was typed and attached in a chat, kept while another chat is open (until the app quits). */
export interface Draft {
  text: string
  files: Attachment[]
  previews: Record<string, string>
}

export const drafts = new Map<string, Draft>()
