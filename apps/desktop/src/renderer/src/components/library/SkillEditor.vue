<script setup lang="ts">
// A skill's SKILL.md: edit it or see it as it reads, and the files beside it.
import type { LibraryDetail } from '@bosun/client'
import { MarkdownText, UiButton } from '@bosun/ui'
import { FileText } from 'lucide-vue-next'
import { ref, watch } from 'vue'
import { AREA } from '../../lib/botEdit'
import { app } from '../../store'
import Segmented from '../settings/Segmented.vue'

const props = defineProps<{ detail: LibraryDetail; readonly?: boolean }>()
const emit = defineEmits<{ save: [text: string] }>()
const text = ref(props.detail.text)
const view = ref<'edit' | 'preview'>('edit')
watch(() => props.detail, (d) => (text.value = d.text))
</script>

<template>
  <div data-testid="skill-editor">
    <div class="flex items-center gap-2 pb-2">
      <Segmented v-model="view" label="Show" :options="[{ value: 'edit', label: 'SKILL.md' }, { value: 'preview', label: 'Preview', attrs: { 'data-testid': 'skill-preview-tab' } }]" />
      <div class="flex-1" />
      <UiButton v-if="!readonly" size="sm" :disabled="text === detail.text" data-testid="skill-save" @click="emit('save', text)">Save</UiButton>
    </div>
    <textarea
      v-if="view === 'edit'" v-model="text" rows="16" :readonly="readonly" aria-label="SKILL.md" data-testid="skill-text" spellcheck="false"
      :class="AREA" class="font-mono text-[13px] leading-5" />
    <div v-else class="selectable max-h-[480px] overflow-auto rounded-lg border border-border px-4 py-3" data-testid="skill-preview">
      <MarkdownText :text="text.replace(/^---[\s\S]*?\n---\n?/, '')" :dark="app.theme === 'dark'" />
    </div>
    <div v-if="detail.files.length" class="pt-3">
      <h4 class="pb-1 text-xs text-muted-foreground">Files beside it</h4>
      <ul class="text-[13px]" data-testid="skill-files">
        <li v-for="f in detail.files" :key="f" class="flex h-7 items-center gap-2 font-mono text-muted-foreground"><FileText :size="13" :stroke-width="1.75" class="shrink-0" /><span class="truncate">{{ f }}</span></li>
      </ul>
    </div>
    <p v-if="detail.ignored?.length" class="pt-2 text-xs text-muted-foreground" data-testid="skill-ignored">
      Not given to the agent: {{ detail.ignored.join(', ') }}. It still asks before using a tool.
    </p>
    <p class="pt-2 text-xs text-faint-foreground selectable truncate" :title="detail.item.path">{{ detail.item.path.split('/').slice(-2).join('/') }}</p>
  </div>
</template>
