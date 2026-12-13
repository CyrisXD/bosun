<script setup lang="ts">
// A picture in a chat message. One that cannot be shown (no URL left, blocked, or failed to load)
// is a quiet "no longer available" card with its description, never a broken-image icon.
// A click opens it at full size over the app; a click anywhere or Escape closes it.
import { ImageOff, X } from 'lucide-vue-next'
import { onBeforeUnmount, ref, watch } from 'vue'

const props = defineProps<{ url: string; alt: string }>()
const failed = ref(false)
const big = ref(false)
watch(() => props.url, () => (failed.value = false))

function onKey(e: KeyboardEvent): void {
  if (e.key !== 'Escape') return
  // Escape closes the picture only, not a dialog or panel behind it.
  e.stopPropagation()
  e.preventDefault()
  big.value = false
}
watch(big, (on) => (on ? window.addEventListener('keydown', onKey, true) : window.removeEventListener('keydown', onKey, true)))
onBeforeUnmount(() => window.removeEventListener('keydown', onKey, true))
</script>

<template>
  <button
    v-if="url && !failed" type="button" data-testid="image-open" :aria-label="alt ? `Open picture: ${alt}` : 'Open picture'"
    class="block max-w-[min(36rem,100%)] cursor-zoom-in rounded-xl focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring" @click="big = true">
    <img data-block="image" :src="url" :alt="alt" class="block max-h-80 max-w-full rounded-xl border border-border" @error="failed = true" />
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
  <Teleport to="body">
    <div
      v-if="big" data-testid="image-viewer" role="dialog" aria-modal="true" :aria-label="alt || 'Picture'"
      class="fixed inset-0 z-[100] flex cursor-zoom-out flex-col items-center justify-center gap-3 bg-black/85 p-6 [-webkit-app-region:no-drag]" @click="big = false">
      <button type="button" aria-label="Close" data-testid="image-close" class="absolute top-4 right-4 grid size-9 place-items-center rounded-full bg-white/10 text-white hover:bg-white/20" @click.stop="big = false">
        <X :size="18" :stroke-width="1.75" />
      </button>
      <img :src="url" :alt="alt" class="min-h-0 max-w-full flex-1 object-contain" @click.stop />
      <p v-if="alt" class="max-w-[60ch] text-center text-[13px] leading-[18px] text-white/80">{{ alt }}</p>
    </div>
  </Teleport>
</template>
