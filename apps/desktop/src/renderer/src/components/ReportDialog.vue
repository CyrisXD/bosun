<script setup lang="ts">
// A problem report, before it goes anywhere: the app drafts it (version, system, what happened,
// the end of the daemon log with secrets and paths taken out), the owner reads and edits all of
// it, and only their click opens it as a new GitHub issue in the browser.
import { UiButton } from '@bosun/ui'
import { ref, watch } from 'vue'
import { WIDE } from '../lib/botEdit'
import { app } from '../store'
import ModalShell from './ModalShell.vue'

const title = ref('')
const body = ref('')
const copied = ref(false)

watch(
  () => app.report,
  async (what) => {
    if (what === null) return
    copied.value = false
    title.value = ''
    body.value = ''
    const daemon = app.hosts.find((h) => h.local)?.info?.version
    const draft = await window.bosunShell.reportDraft(what, daemon)
    // Closed, or opened for something else, while the draft was made.
    if (app.report !== what) return
    title.value = draft.title
    body.value = draft.body
  },
)

const close = (): void => void (app.report = null)
async function copy(): Promise<void> {
  await navigator.clipboard.writeText(`${title.value}\n\n${body.value}`)
  copied.value = true
}
async function send(): Promise<void> {
  await window.bosunShell.reportOpen(title.value.trim() || 'A problem with Bosun', body.value)
  close()
}
</script>

<template>
  <ModalShell :open="app.report !== null" title="Report a problem" width="640px" top="8%" max-height="86vh" @update:open="(o) => !o && close()">
    <form class="flex flex-col gap-3 p-6" data-testid="report-dialog" @submit.prevent="send">
      <div>
        <h2 class="text-[17px] leading-6 font-medium">Report a problem</h2>
        <p class="text-[13px] leading-[18px] text-muted-foreground">
          This opens as a public issue on GitHub, in your browser. Nothing is sent until you post it there. Read it first and take out anything private.
        </p>
      </div>
      <input v-model="title" :class="WIDE" placeholder="What went wrong, in a few words" aria-label="Title" data-testid="report-title" />
      <textarea
        v-model="body" rows="16" spellcheck="false" aria-label="The report" data-testid="report-body"
        class="scroll selectable w-full resize-none rounded-lg border border-input bg-transparent px-2.5 py-2 font-mono text-[12px] leading-[18px] outline-none focus:border-ring" />
      <div class="flex items-center justify-end gap-2 pt-1">
        <UiButton variant="ghost" data-testid="report-cancel" @click="close">Cancel</UiButton>
        <UiButton data-testid="report-copy" @click="copy">{{ copied ? 'Copied' : 'Copy' }}</UiButton>
        <UiButton type="submit" variant="primary" :disabled="!body" data-testid="report-open">Open on GitHub</UiButton>
      </div>
    </form>
  </ModalShell>
</template>
