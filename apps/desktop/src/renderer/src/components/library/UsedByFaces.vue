<script setup lang="ts">
// Who has a library item: a small stack of bot faces and "All bots", "3 bots" or "None".
import { avatarOf } from '../../lib/avatars'
import type { Bot, LibraryItem } from '@bosun/client'
import { BotFace } from '@bosun/ui'
import { computed } from 'vue'
import { usedByText, usersOf } from '../../lib/library'

const props = defineProps<{ item: LibraryItem; bots: Bot[] }>()
const users = computed(() => usersOf(props.item, props.bots))
const shown = computed(() => users.value.slice(0, 4))
</script>

<template>
  <span class="flex shrink-0 items-center gap-1.5 text-[13px] text-muted-foreground" data-testid="used-by" :title="users.map((b) => b.name).join(', ')">
    <span v-if="shown.length" class="flex -space-x-1.5" aria-hidden="true">
      <span v-for="b in shown" :key="b.id" class="rounded-full bg-background ring-2 ring-background"><BotFace :color="b.colour" :image="avatarOf(b)" :size="18" still /></span>
    </span>
    <span class="whitespace-nowrap">{{ usedByText(item, bots) }}</span>
  </span>
</template>
