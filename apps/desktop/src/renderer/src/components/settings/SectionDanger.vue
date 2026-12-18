<script setup lang="ts">
// Deleting: a bot with its chat, or a project with its manager. Asked in place: the first press
// turns the row into the question, with Cancel and the same button that now says what goes.
import type { Bot, Project } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { ref, watch } from 'vue'
import { type HostConn, app } from '../../store'

const props = defineProps<{ host: HostConn; bot: Bot; project: Project | null }>()
const confirm = ref(false)
const error = ref('')
watch(() => props.bot.id, () => (confirm.value = false))

async function remove(): Promise<void> {
  if (!confirm.value) {
    confirm.value = true
    return
  }
  try {
    if (props.project) await props.host.client.call('project.remove', { id: props.project.id })
    else await props.host.client.call('bot.delete', { id: props.bot.id })
    app.sel = null
  } catch (e) {
    error.value = (e as Error).message
  }
}
</script>

<template>
  <div>
    <div class="flex flex-wrap items-center gap-x-4 gap-y-3 rounded-xl border px-4 py-3" :class="confirm ? 'border-destructive/50' : 'border-border'" :role="confirm ? 'alertdialog' : undefined">
      <p class="min-w-0 flex-1 basis-[200px] text-[13px] leading-[18px]" :class="confirm ? 'text-foreground' : 'text-muted-foreground'">
        <template v-if="project">
          {{ confirm ? `Delete ${project.name} and its manager's chat?` : 'Deletes the project here and its manager with its chat.' }}
          The folder stays; the manager's memory is saved in <span class="font-mono">.bosun/</span> first.
        </template>
        <template v-else>{{ confirm ? `Delete ${bot.name}?` : `Deletes ${bot.name}` }} with its chat, memory and routines. This cannot be undone.</template>
      </p>
      <div class="flex shrink-0 gap-1.5">
        <UiButton v-if="confirm" variant="ghost" size="sm" data-testid="danger-cancel" @click="confirm = false">Cancel</UiButton>
        <UiButton v-if="project" variant="destructive" size="sm" data-testid="project-delete" @click="remove">{{ confirm ? 'Delete project and manager' : 'Delete project' }}</UiButton>
        <UiButton v-else variant="destructive" size="sm" data-testid="bot-delete" @click="remove">{{ confirm ? 'Delete this agent and its chat' : 'Delete agent' }}</UiButton>
      </div>
    </div>
    <p v-if="error" class="mt-2 text-[13px] text-destructive">{{ error }}</p>
  </div>
</template>
