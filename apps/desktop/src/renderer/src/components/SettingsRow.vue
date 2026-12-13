<script setup lang="ts">
// One row of a settings list: a label (with an optional hint under it) and its control. Where the
// list is under 420 px (a slim fold of the right panel) a control that does not fit drops under
// its label; a switch stays beside it.
// `data-setting` lets the Settings search jump to the row.
import { settingKey } from '../lib/settingsIndex'

defineProps<{ label: string; hint?: string; stacked?: boolean }>()
</script>

<template>
  <div
    class="settings-row px-4" :data-setting="settingKey(label)"
    :class="stacked ? 'flex flex-col gap-2 py-3' : 'flex flex-wrap items-center gap-x-4 gap-y-2 py-3 @[420px]:min-h-[52px] @[420px]:flex-nowrap @[420px]:py-2'">
    <div class="min-w-0" :class="!stacked && 'flex-1 basis-[150px]'">
      <div>{{ label }}</div>
      <div v-if="hint" class="text-[13px] leading-[18px] text-muted-foreground">{{ hint }}</div>
    </div>
    <div class="min-w-0" :class="!stacked && 'flex max-w-full @[420px]:ml-auto @[420px]:min-w-fit @[420px]:shrink-0 @[420px]:basis-[240px] @[420px]:justify-end'">
      <slot />
    </div>
  </div>
</template>
