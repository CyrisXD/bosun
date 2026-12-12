<script setup lang="ts">
// A row of colour circles: the presets, then one that opens the system colour picker.
// The custom circle wears the colour once one is picked. `update:modelValue` fires live
// while the picker moves, so a face can follow it; callers that save should debounce.
import { computed, ref } from 'vue'
import { BOT_COLORS } from './colours'

const props = defineProps<{ modelValue: string }>()
const emit = defineEmits<{ 'update:modelValue': [hex: string] }>()

const picker = ref<HTMLInputElement>()
const value = computed(() => props.modelValue.toLowerCase())
const isPreset = computed(() => BOT_COLORS.some((c) => c.hex === value.value))
const custom = computed(() => (value.value && !isPreset.value ? value.value : ''))
// The picker only takes #rrggbb; start it from the current colour.
const pickerValue = computed(() => {
  const v = value.value.replace(/^#([0-9a-f])([0-9a-f])([0-9a-f])$/, '#$1$1$2$2$3$3')
  return /^#[0-9a-f]{6}$/.test(v) ? v : BOT_COLORS[0].hex
})

function pick(e: Event) {
  emit('update:modelValue', (e.target as HTMLInputElement).value.toLowerCase())
}
</script>

<template>
  <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Colour">
    <button
      v-for="c in BOT_COLORS" :key="c.hex" type="button" role="radio" :aria-checked="value === c.hex" :aria-label="c.name" :data-colour="c.name"
      class="grid size-7 place-items-center rounded-full border" :class="value === c.hex ? 'border-foreground' : 'border-transparent'"
      @click="emit('update:modelValue', c.hex)">
      <i class="size-4 rounded-full" :style="{ background: c.hex }" />
    </button>
    <span class="relative size-7">
      <button
        type="button" role="radio" :aria-checked="!!custom" :aria-label="custom ? `Custom colour ${custom}` : 'Custom colour'" :title="custom || 'Custom colour'"
        data-colour="Custom" class="grid size-7 place-items-center rounded-full border" :class="custom ? 'border-foreground' : 'border-transparent'"
        @click="picker?.click()">
        <i
          class="size-4 rounded-full" data-testid="colour-custom-dot"
          :style="{ background: custom || 'conic-gradient(#ff7a6e, #ff7ab6, #c58cff, #6f74ff, #3d8bff, #44e3ff, #2fd9c4, #ff7a6e)' }" />
      </button>
      <input
        ref="picker" type="color" tabindex="-1" aria-hidden="true" data-testid="colour-custom-input" :value="pickerValue"
        class="pointer-events-none absolute inset-0 size-full opacity-0" @input="pick" @change="pick" />
    </span>
  </div>
</template>
