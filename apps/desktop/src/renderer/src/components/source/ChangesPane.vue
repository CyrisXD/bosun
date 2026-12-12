<script setup lang="ts">
// The left pane of Source control: what is staged and what is not, the commit box, the branch
// switcher and the stash.
import type { GitFile } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Archive, ArchiveRestore, GitBranch, Minus, Plus, Undo2, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { type MenuEntry, SEP, copyText } from '../../lib/menu'
import { commit, createBranch, discard, popStash, showDiff, src, stage, stash, switchBranch, unstage } from '../../lib/source'
import RowMenu from '../RowMenu.vue'

const status = computed(() => src.status)
const staged = computed(() => (status.value?.files ?? []).filter((f) => f.staged && !f.conflicted))
const unstaged = computed(() => (status.value?.files ?? []).filter((f) => f.unstaged || f.conflicted))
const local = computed(() => (src.refs?.branches ?? []).filter((b) => !b.remote))
const remote = computed(() => (src.refs?.branches ?? []).filter((b) => b.remote && !local.value.some((l) => b.name.endsWith(`/${l.name}`))))

const message = ref('')
const naming = ref(false)
const newName = ref('')
/** The file whose discard is waiting for a yes. */
const asking = ref('')
const confirmPush = ref(false)
watch(() => src.key, () => {
  message.value = ''
  naming.value = false
  asking.value = ''
  confirmPush.value = false
})

const LETTER: Record<string, string> = { M: 'text-warning', A: 'text-success', '?': 'text-success', D: 'text-destructive', U: 'text-destructive' }
const letterOf = (f: GitFile, area: 'staged' | 'unstaged'): string => (area === 'staged' ? f.staged : f.conflicted ? 'U' : f.unstaged === '?' ? 'A' : f.unstaged)
const WORDS: Record<string, string> = { M: 'Changed', A: 'New', D: 'Deleted', R: 'Renamed', U: 'In conflict', T: 'Type changed', C: 'Copied' }
const name = (path: string): string => path.split('/').pop() ?? path
const dir = (path: string): string => path.split('/').slice(0, -1).join('/')
const open = (f: GitFile, area: 'staged' | 'unstaged'): Promise<void> => showDiff({ kind: area === 'staged' ? 'index' : 'worktree', path: f.path, title: f.path })
const isOpen = (f: GitFile, area: 'staged' | 'unstaged'): boolean => src.view?.path === f.path && src.view.kind === (area === 'staged' ? 'index' : 'worktree')

async function doCommit(andPush: boolean): Promise<void> {
  confirmPush.value = false
  if (await commit(message.value, andPush)) message.value = ''
}
async function makeBranch(): Promise<void> {
  const n = newName.value.trim()
  if (!n) return
  await createBranch(n)
  if (!src.error) {
    naming.value = false
    newName.value = ''
  }
}
async function doDiscard(path: string): Promise<void> {
  asking.value = ''
  if (src.view?.path === path) src.view = null
  await discard([path])
}
const ICON = 'grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-40'
function fileMenu(f: GitFile, area: 'staged' | 'unstaged'): MenuEntry[] {
  return [
    { label: 'Open diff', id: 'change-open', run: () => open(f, area) },
    area === 'staged' ? { label: 'Unstage', id: 'change-unstage', run: () => void unstage([f.path]) } : { label: 'Stage', id: 'change-stage', run: () => void stage([f.path]) },
    ...(area === 'unstaged' && !f.conflicted ? [{ label: f.unstaged === '?' ? 'Delete this new file…' : 'Discard changes…', id: 'change-discard', danger: true, run: () => (asking.value = f.path) }] : []),
    SEP,
    { label: 'Copy path', id: 'change-copy-path', run: () => copyText(f.path) },
  ]
}
const ROW_ICON = 'grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground'
</script>

<template>
  <aside class="flex max-h-[44%] w-full shrink-0 flex-col border-b border-border @[900px]:max-h-none @[900px]:w-[300px] @[900px]:border-r @[900px]:border-b-0" data-testid="changes" aria-label="Changes">
    <div class="flex h-10 shrink-0 items-center gap-1 pr-2 pl-5">
      <GitBranch :size="14" :stroke-width="1.75" class="shrink-0 text-muted-foreground" />
      <span v-if="src.worker" class="min-w-0 flex-1 truncate px-1 text-[13px]" data-testid="branch-name-fixed">{{ status?.branch || 'No branch' }}</span>
      <select
        v-else class="h-7 min-w-0 flex-1 rounded-lg bg-transparent px-1 text-[13px] outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring" aria-label="Branch"
        data-testid="branch-select" :value="status?.branch ?? ''" :disabled="src.busy" @change="switchBranch(($event.target as HTMLSelectElement).value)">
        <option v-if="status && !status.branch" value="" disabled>No branch</option>
        <option v-for="b in local" :key="b.name" :value="b.name">{{ b.name }}</option>
        <optgroup v-if="remote.length" label="Remote">
          <option v-for="b in remote" :key="b.name" :value="b.name">{{ b.name }}</option>
        </optgroup>
      </select>
      <template v-if="!src.worker">
        <button type="button" :class="ICON" title="New branch from here" aria-label="New branch" data-testid="branch-new" @click="naming = !naming"><Plus :size="15" :stroke-width="1.75" /></button>
        <button type="button" :class="ICON" title="Stash all changes" aria-label="Stash changes" data-testid="stash-push" :disabled="src.busy || !status?.files.length" @click="stash()"><Archive :size="15" :stroke-width="1.75" /></button>
        <button type="button" :class="ICON" class="relative" :title="status?.stashes ? `Bring back the last stash (${status.stashes} kept)` : 'Nothing stashed'" aria-label="Pop stash" data-testid="stash-pop" :data-count="status?.stashes ?? 0" :disabled="src.busy || !status?.stashes" @click="popStash()">
          <ArchiveRestore :size="15" :stroke-width="1.75" />
        </button>
      </template>
    </div>
    <form v-if="naming" class="flex shrink-0 items-center gap-1.5 px-3 pb-2" @submit.prevent="makeBranch">
      <input v-model="newName" class="selectable h-7 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2 text-[13px] outline-none placeholder:text-faint-foreground focus:border-ring" placeholder="New branch name" aria-label="New branch name" data-testid="branch-name" autofocus />
      <UiButton size="sm" variant="primary" type="submit" data-testid="branch-create" :disabled="!newName.trim() || src.busy">Create</UiButton>
    </form>

    <div class="shrink-0 px-3 pb-3">
      <textarea
        v-model="message" rows="3" class="selectable scroll block w-full resize-none rounded-lg border border-input bg-transparent px-2.5 py-1.5 outline-none placeholder:text-faint-foreground focus:border-ring"
        placeholder="Commit message" aria-label="Commit message" data-testid="commit-message" @keydown.meta.enter.prevent="staged.length && message.trim() && doCommit(false)" />
      <div v-if="confirmPush" class="mt-2 flex items-center gap-1.5 text-[13px]" data-testid="push-confirm">
        <span class="min-w-0 flex-1 truncate text-muted-foreground">Commit and push {{ status?.branch }}?</span>
        <UiButton size="sm" variant="primary" data-testid="push-yes" @click="doCommit(true)">Push</UiButton>
        <UiButton size="sm" variant="ghost" @click="confirmPush = false">Cancel</UiButton>
      </div>
      <div v-else class="mt-2 flex gap-1.5">
        <UiButton size="sm" variant="primary" class="flex-1" data-testid="commit" :disabled="!staged.length || !message.trim() || src.busy" :title="staged.length ? 'Commit what is staged (⌘↩)' : 'Stage a file first'" @click="doCommit(false)">Commit</UiButton>
        <UiButton size="sm" data-testid="commit-push" :disabled="!staged.length || !message.trim() || src.busy" @click="confirmPush = true">Commit and push</UiButton>
      </div>
      <p v-if="src.error" class="selectable mt-2 flex items-start gap-1 text-[13px] leading-[18px] text-destructive" data-testid="source-error">
        <span class="min-w-0 flex-1 break-words">{{ src.error }}</span>
        <button type="button" class="grid size-5 shrink-0 place-items-center rounded-md hover:bg-accent" aria-label="Dismiss" @click="src.error = ''"><X :size="12" /></button>
      </p>
    </div>

    <div class="scroll min-h-0 flex-1 border-t border-border pt-2 pb-3">
      <template v-for="area in (['staged', 'unstaged'] as const)" :key="area">
        <section v-if="area === 'unstaged' || staged.length" class="pb-2 last:pb-0" :data-testid="`${area}-list`">
          <div class="flex h-8 items-center gap-1.5 pr-3 pl-5 text-[13px]">
            <h3 class="font-medium">{{ area === 'staged' ? 'Staged' : 'Changes' }}</h3>
            <span class="text-muted-foreground tabular-nums">{{ (area === 'staged' ? staged : unstaged).length || '' }}</span>
            <button v-if="area === 'staged'" type="button" class="ml-auto h-7 rounded-md px-2 text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="unstage-all" @click="unstage(staged.map((f) => f.path))">Unstage all</button>
            <button v-else-if="unstaged.length" type="button" class="ml-auto h-7 rounded-md px-2 text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="stage-all" @click="stage(unstaged.map((f) => f.path))">Stage all</button>
          </div>
          <p v-if="area === 'unstaged' && status && !unstaged.length" class="px-5 text-[13px] text-muted-foreground" data-testid="changes-clean">{{ staged.length ? 'Everything is staged.' : 'No changes.' }}</p>
          <RowMenu v-for="f in area === 'staged' ? staged : unstaged" :key="f.path" :items="fileMenu(f, area)">
          <div
            class="group mx-3 flex h-7 items-center gap-1 rounded-lg pr-1 pl-2 hover:bg-secondary" :class="isOpen(f, area) && 'bg-secondary'"
            data-testid="change-row" :data-path="f.path" :data-area="area" :data-letter="letterOf(f, area)">
            <template v-if="asking === f.path && area === 'unstaged'">
              <span class="min-w-0 flex-1 truncate text-[13px]">{{ f.unstaged === '?' ? 'Delete' : 'Discard changes to' }} {{ name(f.path) }}?</span>
              <UiButton size="xs" variant="destructive" data-testid="change-discard-yes" @click="doDiscard(f.path)">{{ f.unstaged === '?' ? 'Delete' : 'Discard' }}</UiButton>
              <UiButton size="xs" variant="ghost" @click="asking = ''">Keep</UiButton>
            </template>
            <template v-else>
              <button type="button" class="flex h-full min-w-0 flex-1 items-center gap-2 text-left" :title="`${f.orig_path ? `${f.orig_path} → ` : ''}${f.path} · ${WORDS[letterOf(f, area)] ?? ''}`" @click="open(f, area)">
                <span class="w-3 shrink-0 text-center font-mono text-xs" :class="LETTER[letterOf(f, area)] ?? 'text-muted-foreground'">{{ letterOf(f, area) }}</span>
                <span class="truncate text-[13px]">{{ name(f.path) }}</span>
                <span class="min-w-0 flex-1 truncate text-xs text-faint-foreground">{{ dir(f.path) }}</span>
              </button>
              <span class="hidden shrink-0 items-center group-focus-within:flex group-hover:flex">
                <button v-if="area === 'staged'" type="button" :class="ROW_ICON" title="Unstage" aria-label="Unstage" data-testid="change-unstage" @click="unstage([f.path])"><Minus :size="14" /></button>
                <template v-else>
                  <button v-if="!f.conflicted" type="button" :class="ROW_ICON" :title="f.unstaged === '?' ? 'Delete this new file' : 'Discard changes'" aria-label="Discard" data-testid="change-discard" @click="asking = f.path"><Undo2 :size="14" /></button>
                  <button type="button" :class="ROW_ICON" title="Stage" aria-label="Stage" data-testid="change-stage" @click="stage([f.path])"><Plus :size="14" /></button>
                </template>
              </span>
            </template>
          </div>
          </RowMenu>
        </section>
      </template>
    </div>
  </aside>
</template>
