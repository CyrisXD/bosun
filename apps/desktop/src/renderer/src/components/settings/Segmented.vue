<script setup lang="ts" generic="T extends string">
// A few choices side by side, one of them on: effort, approvals, theme, vault access.
defineProps<{ options: { value: T; label: string; attrs?: Record<string, string> }[]; label: string }>()
const model = defineModel<T>({ required: true })
</script>

<template>
  <div class="inline-flex w-fit max-w-full shrink-0 rounded-lg bg-secondary p-0.5" role="radiogroup" :aria-label="label">
    <button
      v-for="o in options" :key="o.value" type="button" role="radio" :aria-checked="model === o.value" v-bind="o.attrs"
      class="h-7 rounded-md px-3 text-[13px] whitespace-nowrap transition-colors duration-150" :class="model === o.value ? 'bg-popover text-foreground' : 'text-muted-foreground hover:text-foreground'"
      @click="model = o.value">
      {{ o.label }}
    </button>
  </div>
</template>
