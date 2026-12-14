<script setup lang="ts">
// What `/` offers in the message field: the bot's skills, then Bosun's own commands. The same
// list as `@`'s (look and keys); the composer owns the typing, this only draws the rows.
import { avatarById } from '../lib/avatars'
import { BotFace, type SlashOption } from '@bosun/ui'
import { BookmarkMinus, BookmarkPlus, Bot, Eraser, Lightbulb, ShieldCheck, Shrink, Square, Wallet, Wrench } from 'lucide-vue-next'
import { computed, nextTick, onMounted, ref, watch } from 'vue'

const props = defineProps<{ options: SlashOption[]; picked: number }>()
const emit = defineEmits<{ pick: [o: SlashOption]; hover: [i: number] }>()

const ICON = { clear: Eraser, compact: Shrink, model: Bot, thinking: Lightbulb, approvals: ShieldCheck, remember: BookmarkPlus, forget: BookmarkMinus, usage: Wallet, stop: Square } as const
/** Rows with a head before the first skill and the first command. */
const rows = computed(() => props.options.map((o, i) => ({ o, i, head: i === 0 || props.options[i - 1]!.kind !== o.kind ? (o.kind === 'skill' ? 'Skills' : 'Commands') : '' })))
const list = ref<HTMLElement | null>(null)
/** More rows below the fold: the last one fades, so a row cut in half reads as "scroll". */
const more = ref(false)
function measure(): void {
  const el = list.value
  more.value = !!el && el.scrollTop + el.clientHeight < el.scrollHeight - 2
}
watch(
  () => props.picked,
  () => void nextTick(() => (list.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }), measure())),
)
watch(() => props.options.length, () => void nextTick(measure), { immediate: true })
onMounted(measure)
</script>

<template>
  <ul ref="list" class="scroll absolute bottom-full left-6 z-10 mb-1 max-h-[min(360px,50vh)] w-[360px] max-w-[calc(100%-48px)] overflow-y-auto rounded-xl border border-border bg-popover p-1 shadow-lg"
    :data-more="more || undefined" role="listbox" aria-label="Skills and commands" data-testid="slash-list" @scroll.passive="measure">
    <template v-for="r in rows" :key="r.o.kind + r.o.name + (r.o.bot?.id ?? '')">
      <li v-if="r.head" role="presentation" class="px-2 pt-1.5 pb-1 text-xs text-faint-foreground" data-testid="slash-group">{{ r.head }}</li>
      <li
        role="option" :aria-selected="r.i === picked" data-testid="slash-option" :data-name="r.o.name" :data-kind="r.o.kind"
        class="flex h-9 cursor-default items-center gap-2.5 rounded-lg px-2" :class="r.i === picked && 'bg-accent'" @mousedown.prevent="emit('pick', r.o)" @mousemove="emit('hover', r.i)">
        <BotFace v-if="r.o.bot" :color="r.o.bot.colour" :image="avatarById(r.o.bot.id)" :size="20" still class="shrink-0" :title="r.o.bot.name" />
        <span v-else class="grid size-5 shrink-0 place-items-center rounded-md bg-secondary text-muted-foreground">
          <component :is="r.o.kind === 'skill' ? Wrench : ICON[r.o.name as keyof typeof ICON]" :size="12" :stroke-width="2" />
        </span>
        <span class="shrink-0" data-testid="slash-name">/{{ r.o.name }}<span v-if="r.o.arg" class="text-faint-foreground">{{ ` ${r.o.arg}` }}</span></span>
        <span class="min-w-0 flex-1 truncate text-xs text-muted-foreground" :title="r.o.description" data-testid="slash-detail">{{ r.o.bot ? `${r.o.bot.name} · ` : '' }}{{ r.o.description }}</span>
      </li>
    </template>
    <li v-if="more" role="presentation" aria-hidden="true" class="pointer-events-none sticky -bottom-1 -mx-1 -mt-10 h-10 bg-gradient-to-t from-popover to-transparent" data-testid="slash-more" />
  </ul>
</template>
