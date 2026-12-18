// How the chat reads, for the person at this computer: text size, how wide the chat column is and
// how far apart its lines are. Kept on this computer (localStorage) and applied as CSS variables, so
// the chat and its composer follow without any component knowing.
import { reactive } from 'vue'

export const TEXT_SIZES = { sm: 0.9, md: 1, lg: 1.15, xl: 1.3 } as const
export const WIDTHS = { narrow: '40rem', normal: '48rem', wide: '64rem', full: '100%' } as const
export type TextSize = keyof typeof TEXT_SIZES
export type ChatWidth = keyof typeof WIDTHS
export type LineSpacing = 'normal' | 'relaxed'

export const TEXT_LABELS: Record<TextSize, string> = { sm: 'Small', md: 'Default', lg: 'Large', xl: 'Larger' }
export const WIDTH_LABELS: Record<ChatWidth, string> = { narrow: 'Narrow', normal: 'Default', wide: 'Wide', full: 'Full' }

function read<T extends string>(key: string, allowed: readonly T[], otherwise: T): T {
  const v = localStorage.getItem(key)
  return v && (allowed as readonly string[]).includes(v) ? (v as T) : otherwise
}

export const chatLook = reactive({
  text: read<TextSize>('bosun.chatText', Object.keys(TEXT_SIZES) as TextSize[], 'md'),
  width: read<ChatWidth>('bosun.chatWidth', Object.keys(WIDTHS) as ChatWidth[], 'normal'),
  lines: read<LineSpacing>('bosun.chatLines', ['normal', 'relaxed'], 'normal'),
})

export function applyChatLook(): void {
  const root = document.documentElement
  root.style.setProperty('--chat-zoom', String(TEXT_SIZES[chatLook.text]))
  root.style.setProperty('--chat-width', WIDTHS[chatLook.width])
  root.dataset.chatLines = chatLook.lines
}

export function setChatText(v: TextSize): void {
  chatLook.text = v
  localStorage.setItem('bosun.chatText', v)
  applyChatLook()
}
export function setChatWidth(v: ChatWidth): void {
  chatLook.width = v
  localStorage.setItem('bosun.chatWidth', v)
  applyChatLook()
}
export function setChatLines(v: LineSpacing): void {
  chatLook.lines = v
  localStorage.setItem('bosun.chatLines', v)
  applyChatLook()
}
