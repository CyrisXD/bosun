export { default as BotFace } from './BotFace.vue'
export { default as UiButton } from './UiButton.vue'
export { default as MarkdownText } from './MarkdownText.vue'
export { default as BlockView } from './blocks/BlockView.vue'
export { default as ToolSteps } from './blocks/ToolSteps.vue'
export { default as DecisionCard } from './blocks/DecisionCard.vue'
export { default as ApprovalCard } from './blocks/ApprovalCard.vue'
export { BOT_STATES, faceForStatus, ticker } from './botface'
export { cardsLast } from './lib/blocks'
export { cardFailed, cardText } from './lib/cardSend'
export type { BotFaceState } from './botface'

/** Bot glow colours. Never amber or green: those mean warning and success. */
export const BOT_COLORS = [
  { name: 'Cyan', hex: '#44e3ff' },
  { name: 'Teal', hex: '#2fd9c4' },
  { name: 'Blue', hex: '#3d8bff' },
  { name: 'Violet', hex: '#9a6bff' },
  { name: 'Lavender', hex: '#c58cff' },
  { name: 'Pink', hex: '#ff7ab6' },
  { name: 'Indigo', hex: '#6f74ff' },
  { name: 'Coral', hex: '#ff7a6e' },
] as const
export { pictureUrl } from './lib/picture'
