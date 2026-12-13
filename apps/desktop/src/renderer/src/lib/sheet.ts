// The sheet: long editing opened over the chat at a comfortable width, so the right panel keeps
// only switches, pickers and short fields. One sheet at a time; `SettingsSheet.vue` (mounted once
// in App.vue) draws whatever is open here. Folds call the `open…` helpers below.
import type { Routine } from '@bosun/client'
import { type Component, markRaw, shallowReactive } from 'vue'
import InstructionsEditor from '../components/settings/InstructionsEditor.vue'
import MemoryEditor from '../components/settings/MemoryEditor.vue'
import RoutineForm from '../components/settings/RoutineForm.vue'
import type { HostConn } from '../store'

export interface SheetSpec {
  title: string
  /** A quiet line under the title, like the bot's name. */
  subtitle?: string
  /** The bot the sheet is about: its face sits beside the title. */
  colour?: string
  component: Component
  /** Read on every render, so the sheet follows the bot as it changes. `null` closes the sheet
   * (the bot was deleted). */
  props: () => Record<string, unknown> | null
  /** Events from the component, by name: `{ done: closeSheet }`. */
  on?: Record<string, (...args: unknown[]) => void>
  /** "Open in Library" and where it goes. */
  library?: () => void
  /** 'wide' for editors (880 px), 'form' for forms (640 px). */
  width?: 'wide' | 'form'
}

export const sheet = shallowReactive<{ spec: SheetSpec | null }>({ spec: null })

export function openSheet(spec: SheetSpec): void {
  sheet.spec = { ...spec, component: markRaw(spec.component) }
}
export function closeSheet(): void {
  sheet.spec = null
}

const botOf = (host: HostConn, botId: string) => host.bots.find((b) => b.id === botId) ?? null

/** The bot's instructions, Write and Preview, full height. */
export function openInstructions(host: HostConn, botId: string): void {
  const bot = botOf(host, botId)
  openSheet({
    title: 'Instructions',
    subtitle: bot?.name,
    colour: bot?.colour,
    component: InstructionsEditor,
    props: () => {
      const b = botOf(host, botId)
      return b && { host, bot: b }
    },
  })
}

/** The bot's memory files, forgetting a line, tidy-up and history. */
export function openMemory(host: HostConn, botId: string): void {
  const bot = botOf(host, botId)
  openSheet({
    title: 'Memory',
    subtitle: bot?.name,
    colour: bot?.colour,
    component: MemoryEditor,
    props: () => {
      const b = botOf(host, botId)
      return b && { host, bot: b }
    },
  })
}

/** A routine's form: a new one (`null`) or one to change. Closes when saved or cancelled. */
export function openRoutine(host: HostConn, botId: string, routine: Routine | null): void {
  const bot = botOf(host, botId)
  openSheet({
    title: routine ? routine.name : 'New routine',
    subtitle: bot?.name,
    colour: bot?.colour,
    component: RoutineForm,
    width: 'form',
    props: () => (botOf(host, botId) ? { host, botId, routine } : null),
    on: { done: closeSheet },
  })
}
