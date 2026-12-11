<script setup lang="ts">
// The bar at the top of a pushed screen: back, a title, and room for one action.
import { ChevronLeft } from 'lucide-vue-next'
import { pop } from '../store'

// A boolean prop that is left out is false in Vue, so the default is spelled out.
withDefaults(defineProps<{ title: string; subtitle?: string; back?: boolean }>(), { back: true })
</script>

<template>
  <header class="safe-top shrink-0 border-b border-border bg-background">
    <div class="flex h-12 items-center gap-1 px-1">
      <button v-if="back" type="button" class="press grid size-11 shrink-0 place-items-center rounded-full" aria-label="Back" data-testid="back" @click="pop">
        <ChevronLeft :size="24" :stroke-width="1.75" />
      </button>
      <slot name="lead" />
      <div class="min-w-0 flex-1" :class="!back && 'pl-3'">
        <div class="truncate text-[17px] leading-[22px] font-medium" data-testid="screen-title">{{ title }}</div>
        <div v-if="subtitle" class="truncate text-[13px] leading-[16px] text-muted-foreground" data-testid="screen-subtitle">{{ subtitle }}</div>
      </div>
      <slot />
    </div>
  </header>
</template>
