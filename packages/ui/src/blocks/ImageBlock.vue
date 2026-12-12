<script setup lang="ts">
// A picture in a chat message. One that cannot be shown (no URL left, blocked, or failed to load)
// is a quiet "no longer available" card with its description, never a broken-image icon.
import { ImageOff } from 'lucide-vue-next'
import { ref, watch } from 'vue'

const props = defineProps<{ url: string; alt: string }>()
const failed = ref(false)
watch(() => props.url, () => (failed.value = false))
</script>

<template>
  <img v-if="url && !failed" data-block="image" :src="url" :alt="alt" class="max-h-80 max-w-[min(36rem,100%)] rounded-xl border border-border" @error="failed = true" />
  <div
    v-else data-block="image-missing" :title="alt"
    class="flex max-w-[min(36rem,100%)] items-center gap-2.5 rounded-xl border border-dashed border-border px-3 py-2.5 text-[13px] leading-[18px] text-muted-foreground"
  >
    <ImageOff :size="16" :stroke-width="1.75" class="shrink-0" />
    <span class="min-w-0">
      <span class="block">Picture no longer available</span>
      <span v-if="alt" class="block truncate text-faint-foreground">{{ alt }}</span>
    </span>
  </div>
</template>
