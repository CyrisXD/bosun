<script setup lang="ts">
// Delete, asked in place: the button turns into the question with Cancel and Delete. Nothing is
// deleted until the second press. `testid` names the first button; the others add -confirm and
// -cancel.
import { UiButton } from '@bosun/ui'
import { Trash2 } from 'lucide-vue-next'
import { watch } from 'vue'

const props = defineProps<{ question: string; label?: string; confirm?: string; testid?: string; icon?: boolean; resetKey?: unknown }>()
const emit = defineEmits<{ confirm: [] }>()
/** Bound by a row that hides its own content while the question shows. */
const asking = defineModel<boolean>('asking', { default: false })
watch(() => props.resetKey, () => (asking.value = false))
</script>

<template>
  <div v-if="asking" class="flex w-full flex-wrap items-center gap-x-3 gap-y-2" role="alertdialog" :aria-label="question" :data-testid="testid && `${testid}-ask`">
    <p class="min-w-0 flex-1 basis-[180px] text-[13px] leading-[18px]">{{ question }}</p>
    <div class="flex shrink-0 gap-1.5">
      <UiButton size="sm" variant="ghost" :data-testid="testid && `${testid}-cancel`" @click="asking = false">Cancel</UiButton>
      <UiButton size="sm" variant="destructive" :data-testid="testid && `${testid}-confirm`" @click="((asking = false), emit('confirm'))">{{ confirm ?? 'Delete' }}</UiButton>
    </div>
  </div>
  <button
    v-else-if="icon" type="button" class="grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="label ?? 'Delete'"
    :data-testid="testid" @click="asking = true">
    <Trash2 :size="14" :stroke-width="1.75" />
  </button>
  <UiButton v-else size="sm" variant="ghost" class="text-destructive" :data-testid="testid" @click="asking = true">{{ label ?? 'Delete' }}</UiButton>
</template>
