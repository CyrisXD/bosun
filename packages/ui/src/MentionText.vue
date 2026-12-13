<script setup lang="ts">
// The owner's words with the bots and projects they tagged drawn as chips in the bot's or
// project's colour, after the skill they asked for (`/name`) when there is one. Plain text
// otherwise; the bubble around it is the app's.
import type { Block } from '@bosun/client'
import { computed } from 'vue'
import { type MentionBlock, mentionSegments } from './lib/mentions'

const props = defineProps<{ text: string; blocks: readonly Block[]; colourOf?: (m: MentionBlock) => string | undefined }>()
const parts = computed(() =>
  mentionSegments(
    props.text,
    props.blocks.filter((b): b is MentionBlock => b.type === 'mention'),
  ),
)
const skill = computed(() => props.blocks.find((b): b is Extract<Block, { type: 'skill_use' }> => b.type === 'skill_use')?.name)
const QUIET = { background: 'color-mix(in srgb, currentColor 14%, transparent)', boxShadow: 'inset 0 0 0 1px color-mix(in srgb, currentColor 28%, transparent)' }
function tint(m: MentionBlock): Record<string, string> {
  const c = props.colourOf?.(m) || 'currentColor'
  return { background: `color-mix(in srgb, ${c} 22%, transparent)`, boxShadow: `inset 0 0 0 1px color-mix(in srgb, ${c} 45%, transparent)` }
}
</script>

<template>
  <span v-if="skill" data-testid="skill-chip" :data-name="skill" :title="`Skill ${skill}`" class="rounded-[5px] px-1 py-px font-medium whitespace-nowrap" :class="text && 'mr-1'" :style="QUIET">/{{ skill }}</span>
  <template v-for="(p, i) in parts" :key="i">
    <span
      v-if="'mention' in p" data-testid="mention-chip" :data-kind="p.mention.kind" :data-id="p.mention.id" :title="p.mention.kind === 'project' ? `Project ${p.mention.name}` : p.mention.name"
      class="rounded-[5px] px-1 py-px font-medium whitespace-nowrap" :style="tint(p.mention)">@{{ p.mention.name }}</span>
    <template v-else>{{ p.text }}</template>
  </template>
</template>
