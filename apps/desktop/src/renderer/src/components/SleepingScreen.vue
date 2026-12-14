<script setup lang="ts">
// A sleeping (or not yet started) computer's screen: a dimmed sketch of its desktop. Clicking it
// wakes or starts the computer.
import { Moon, Power } from 'lucide-vue-next'

defineProps<{ busy?: boolean; fresh?: boolean }>()
defineEmits<{ wake: [] }>()
</script>

<template>
  <button
    type="button" class="group relative block aspect-[1280/800] w-full overflow-hidden rounded-lg border border-border bg-secondary/40 text-muted-foreground transition-colors hover:border-ring hover:text-foreground disabled:pointer-events-none"
    :disabled="busy" :aria-label="fresh ? 'Start the computer' : 'Wake the computer'" :data-testid="fresh ? 'computer-start' : 'computer-wake'" @click="$emit('wake')">
    <svg class="absolute inset-0 size-full opacity-40 transition-opacity group-hover:opacity-60" viewBox="0 0 320 200" fill="none" aria-hidden="true">
      <!-- A browser window on the desktop. -->
      <rect x="24" y="18" width="272" height="148" rx="6" fill="currentColor" fill-opacity=".06" stroke="currentColor" stroke-opacity=".35" />
      <path d="M24 38h272" stroke="currentColor" stroke-opacity=".3" />
      <circle cx="36" cy="28" r="2.5" fill="currentColor" fill-opacity=".45" />
      <circle cx="45" cy="28" r="2.5" fill="currentColor" fill-opacity=".45" />
      <circle cx="54" cy="28" r="2.5" fill="currentColor" fill-opacity=".45" />
      <rect x="70" y="24" width="150" height="8" rx="4" fill="currentColor" fill-opacity=".14" />
      <!-- The page: a heading, lines of text and a picture. -->
      <rect x="40" y="54" width="96" height="9" rx="2" fill="currentColor" fill-opacity=".22" />
      <rect x="40" y="72" width="130" height="5" rx="2" fill="currentColor" fill-opacity=".14" />
      <rect x="40" y="83" width="118" height="5" rx="2" fill="currentColor" fill-opacity=".14" />
      <rect x="40" y="94" width="124" height="5" rx="2" fill="currentColor" fill-opacity=".14" />
      <rect x="40" y="114" width="44" height="14" rx="4" fill="currentColor" fill-opacity=".2" />
      <rect x="190" y="54" width="90" height="74" rx="4" fill="currentColor" fill-opacity=".08" stroke="currentColor" stroke-opacity=".18" />
      <path d="m196 120 22-24 16 16 10-10 30 18" stroke="currentColor" stroke-opacity=".28" stroke-linejoin="round" />
      <circle cx="258" cy="72" r="6" fill="currentColor" fill-opacity=".18" />
      <!-- The taskbar. -->
      <rect x="0" y="182" width="320" height="18" fill="currentColor" fill-opacity=".08" />
      <rect x="8" y="187" width="8" height="8" rx="2" fill="currentColor" fill-opacity=".3" />
      <rect x="22" y="187" width="8" height="8" rx="2" fill="currentColor" fill-opacity=".2" />
      <rect x="286" y="188" width="26" height="6" rx="3" fill="currentColor" fill-opacity=".2" />
    </svg>
    <span class="absolute inset-0 grid place-items-center">
      <span class="flex items-center gap-2 rounded-full bg-popover/90 px-3 py-1.5 text-[13px] shadow-sm ring-1 ring-border">
        <component :is="fresh ? Power : Moon" :size="14" :stroke-width="1.75" />{{ fresh ? (busy ? 'Starting…' : 'Not started. Click to start.') : busy ? 'Waking…' : 'Sleeping. Click to wake.' }}
      </span>
    </span>
  </button>
</template>
