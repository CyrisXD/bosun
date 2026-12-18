<script setup lang="ts">
// Asks people to help fund Bosun. Each way to give opens in the system browser.
import { UiButton } from '@bosun/ui'
import { ExternalLink, Heart } from 'lucide-vue-next'
import { SUPPORT_LINKS } from '../lib/support'
import ModalShell from './ModalShell.vue'

const open = defineModel<boolean>('open', { required: true })
const give = (url: string): void => void window.bosunShell.openExternal(url)
</script>

<template>
  <ModalShell v-model:open="open" title="Support Bosun" width="420px">
    <div class="p-5" data-testid="support-dialog">
      <div class="flex items-center gap-2">
        <Heart :size="16" :stroke-width="1.75" class="text-muted-foreground" />
        <h2 class="text-[15px] font-medium">Support Bosun</h2>
      </div>
      <p class="mt-2 text-[13px] leading-[18px] text-muted-foreground">
        Bosun is built and maintained by one person. Your support pays for the time to fix bugs, keep up with new
        agents and models, and add what people ask for.
      </p>
      <p class="mt-2 text-[13px] leading-[18px] text-muted-foreground">Any amount helps, once or every month.</p>
      <div class="mt-4 flex flex-col gap-2">
        <button
          v-for="l in SUPPORT_LINKS" :key="l.id" type="button" data-testid="support-link" :data-link="l.id"
          class="flex items-center gap-3 rounded-lg border border-border px-3 py-2 text-left outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
          @click="give(l.url)">
          <span class="min-w-0 flex-1">
            <span class="block text-[13px] font-medium text-foreground">{{ l.label }}</span>
            <span class="block text-xs text-faint-foreground">{{ l.note }}</span>
          </span>
          <ExternalLink :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
        </button>
      </div>
      <div class="mt-5 flex justify-end">
        <UiButton size="sm" variant="ghost" data-testid="support-close" @click="open = false">Close</UiButton>
      </div>
    </div>
  </ModalShell>
</template>
