<script setup lang="ts">
// A picture in a chat message. One that cannot be shown (no URL left, blocked, or failed to load)
// is a quiet "no longer available" card with its description, never a broken-image icon.
// A click opens the app's one viewer (`ImageViewer.vue`) with the chat's other pictures around it.
// Until it loads it holds a quiet box, so the chat does not jump.
import { ImageOff } from 'lucide-vue-next'
import { ref, watch } from 'vue'
import { openPicture } from '../lib/imageViewer'

const props = defineProps<{ url: string; alt: string }>()
const failed = ref(false)
const loaded = ref(false)
watch(
  () => props.url,
  () => {
    failed.value = false
    loaded.value = false
  },
)
</script>

<template>
  <button
    v-if="url && !failed" type="button" data-testid="image-open" :aria-label="alt ? `Open picture: ${alt}` : 'Open picture'"
    class="block max-w-[min(36rem,100%)] cursor-zoom-in rounded-xl focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
    @click="openPicture(($event.currentTarget as HTMLElement).querySelector('img')!, $event.currentTarget as HTMLElement)">
    <img
      data-block="image" :src="url" :alt="alt" loading="lazy" class="block max-h-80 max-w-full rounded-xl border border-border"
      :class="!loaded && 'min-h-40 min-w-60 bg-secondary'" @load="loaded = true" @error="failed = true" />
  </button>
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
