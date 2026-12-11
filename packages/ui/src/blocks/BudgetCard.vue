<script setup lang="ts">
// A bot or project has spent its budget. The turn, worker or routine run that hit it waits here.
import { computed } from 'vue'
import UiButton from '../UiButton.vue'

const props = defineProps<{
  cardId: string
  scope: string
  name: string
  period: string
  spentUsd: number
  limitUsd: number
  raiseToUsd: number
  decision: string | null
}>()
defineEmits<{ answer: [cardId: string, answer: string] }>()
const usd = (n: number) => `$${n.toFixed(2)}`
const said = computed(
  () =>
    ({ once: 'Allowed once', raise: `Budget raised to ${usd(props.raiseToUsd)}`, stop: 'Stopped', expired: 'Expired, did not run' })[props.decision ?? ''] ??
    props.decision,
)
</script>

<template>
  <div data-block="budget" :data-decided="decision !== null" class="max-w-[min(28rem,100%)] rounded-xl border border-border bg-card px-4 py-3">
    <div class="font-medium">Over budget</div>
    <p class="mt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="budget-card-text">
      {{ scope === 'project' ? `The project ${name}` : name }} has spent {{ usd(spentUsd) }} of its {{ usd(limitUsd) }} budget for {{ period }}.
      <template v-if="decision === null">This is waiting for you.</template>
    </p>
    <div v-if="decision === null" class="mt-3 space-y-1.5">
      <UiButton variant="primary" block data-testid="budget-once" @click="$emit('answer', cardId, 'once')">Allow this once</UiButton>
      <UiButton block data-testid="budget-raise" @click="$emit('answer', cardId, 'raise')">Raise budget to {{ usd(raiseToUsd) }}</UiButton>
      <UiButton block data-testid="budget-stop" @click="$emit('answer', cardId, 'stop')">Stop</UiButton>
    </div>
    <div v-else class="mt-1.5 text-[13px] text-muted-foreground" data-testid="budget-decision">{{ said }}</div>
  </div>
</template>
