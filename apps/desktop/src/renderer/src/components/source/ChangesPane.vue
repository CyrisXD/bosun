<script setup lang="ts">
// The left pane of Source control: the branch and what it follows (fetch, pull, push, merge,
// rebase), what is in conflict, staged and changed, the commit box and the stash.
import { keys } from '../../lib/keys'
import type { GitFile } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { Archive, ArchiveRestore, ArrowDown, ArrowUp, Check, GitBranch, GitMerge, Minus, Plus, RefreshCw, Undo2, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { type MenuEntry, SEP, copyText } from '../../lib/menu'
import { abortOp, commit, continueOp, createBranch, discard, fetchRemote, mergeBranch, popStash, pull, push, rebaseOnto, resolve, showDiff, src, stage, stash, switchBranch, unstage } from '../../lib/source'
import RowMenu from '../RowMenu.vue'

const status = computed(() => src.status)
const staged = computed(() => (status.value?.files ?? []).filter((f) => f.staged && !f.conflicted))
const unstaged = computed(() => (status.value?.files ?? []).filter((f) => f.unstaged && !f.conflicted))
const conflicted = computed(() => (status.value?.files ?? []).filter((f) => f.conflicted))
/** A merge, rebase, cherry-pick or revert that stopped part way. */
const op = computed(() => status.value?.op ?? null)
const OPS: Record<string, { doing: string; name: string }> = {
  merge: { doing: 'Merging', name: 'merge' },
  rebase: { doing: 'Rebasing', name: 'rebase' },
  'cherry-pick': { doing: 'Cherry-picking', name: 'cherry-pick' },
  revert: { doing: 'Reverting', name: 'revert' },
}
const opTitle = computed(() => {
  const o = op.value
  if (!o) return ''
  const branch = status.value?.branch
  if (o.kind === 'merge') return `Merging ${o.with}${branch ? ` into ${branch}` : ''}`
  if (o.kind === 'rebase') return `Rebasing${branch ? ` ${branch}` : ''} onto ${o.with}${o.steps && o.steps > 1 ? ` (commit ${o.step} of ${o.steps})` : ''}`
  return `${OPS[o.kind]?.doing ?? o.kind} ${o.with}`
})
/** Whose version each side is, in words. In a rebase git's "ours" is the branch rebased onto. */
const sides = computed((): { ours: string; theirs: string } => {
  const o = op.value
  const branch = status.value?.branch || 'this branch'
  if (o?.kind === 'merge') return { ours: branch, theirs: o.with }
  if (o?.kind === 'rebase') return { ours: o.with, theirs: `${branch}'s commit` }
  return { ours: branch, theirs: 'the commit' }
})
/** Whether this repo has a remote at all. */
const hasRemote = computed(() => Boolean(status.value?.upstream) || (src.refs?.branches ?? []).some((b) => b.remote))
const syncLine = computed(() => {
  const st = status.value
  if (!st?.upstream) return 'Not pushed yet'
  const parts = [st.behind && `${st.behind} behind`, st.ahead && `${st.ahead} ahead`].filter(Boolean)
  return `${st.upstream} · ${parts.length ? parts.join(', ') : 'up to date'}`
})
/** Branches that can be merged in or rebased onto: every one but the one checked out. */
const others = computed(() => (src.refs?.branches ?? []).filter((b) => b.name !== status.value?.branch))
const local = computed(() => (src.refs?.branches ?? []).filter((b) => !b.remote))
const remote = computed(() => (src.refs?.branches ?? []).filter((b) => b.remote && !local.value.some((l) => b.name.endsWith(`/${l.name}`))))

const message = ref('')
const naming = ref(false)
const newName = ref('')
/** The file whose discard is waiting for a yes. */
const asking = ref('')
const confirmPush = ref(false)
/** A question in the branch's rows that waits for a yes. */
const sure = ref<'' | 'pull' | 'push' | 'abort'>('')
const joining = ref(false)
const other = ref('')
watch(() => src.key, () => {
  message.value = ''
  naming.value = false
  asking.value = ''
  confirmPush.value = false
  sure.value = ''
  joining.value = false
  other.value = ''
})
// Nothing is asked about a state that is gone.
watch(op, () => (sure.value = ''))

const LETTER: Record<string, string> = { M: 'text-warning', A: 'text-success', '?': 'text-success', D: 'text-destructive', U: 'text-destructive' }
type Area = 'conflicts' | 'staged' | 'unstaged'
const AREAS: Area[] = ['conflicts', 'staged', 'unstaged']
const listOf = (area: Area): GitFile[] => (area === 'conflicts' ? conflicted.value : area === 'staged' ? staged.value : unstaged.value)
const letterOf = (f: GitFile, area: Area): string => (area === 'conflicts' ? 'U' : area === 'staged' ? f.staged : f.unstaged === '?' ? 'A' : f.unstaged)
const WORDS: Record<string, string> = { M: 'Changed', A: 'New', D: 'Deleted', R: 'Renamed', U: 'In conflict', T: 'Type changed', C: 'Copied' }
const name = (path: string): string => path.split('/').pop() ?? path
const dir = (path: string): string => path.split('/').slice(0, -1).join('/')
const open = (f: GitFile, area: Area): Promise<void> => showDiff({ kind: area === 'staged' ? 'index' : 'worktree', path: f.path, title: f.path })
const isOpen = (f: GitFile, area: Area): boolean => src.view?.path === f.path && src.view.kind === (area === 'staged' ? 'index' : 'worktree')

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
/** Pull: asked how only when both sides have new commits; otherwise there is one way. */
function doPull(): void {
  const st = status.value
  if (st && st.ahead > 0 && st.behind > 0) sure.value = 'pull'
  else void pull('merge')
}
function pullAs(mode: 'merge' | 'rebase'): void {
  sure.value = ''
  void pull(mode)
}
function doPush(): void {
  sure.value = ''
  void push()
}
function doAbort(): void {
  sure.value = ''
  if (src.view?.kind === 'worktree') src.view = null
  void abortOp()
}
async function join(how: 'merge' | 'rebase'): Promise<void> {
  const name = other.value
  if (!name) return
  await (how === 'merge' ? mergeBranch(name) : rebaseOnto(name))
  if (!src.error) joining.value = false
}
const ICON = 'grid size-7 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-40'
function fileMenu(f: GitFile, area: Area): MenuEntry[] {
  if (area === 'conflicts') {
    return [
      { label: 'Open diff', id: 'change-open', run: () => open(f, area) },
      { label: 'Mark as resolved', id: 'conflict-resolve', run: () => void resolve([f.path]) },
      SEP,
      { label: `Use the version from ${sides.value.ours}`, id: 'conflict-ours', run: () => void resolve([f.path], 'ours') },
      { label: `Use the version from ${sides.value.theirs}`, id: 'conflict-theirs', run: () => void resolve([f.path], 'theirs') },
      SEP,
      { label: 'Copy path', id: 'change-copy-path', run: () => copyText(f.path) },
    ]
  }
  return [
    { label: 'Open diff', id: 'change-open', run: () => open(f, area) },
    area === 'staged' ? { label: 'Unstage', id: 'change-unstage', run: () => void unstage([f.path]) } : { label: 'Stage', id: 'change-stage', run: () => void stage([f.path]) },
    ...(area === 'unstaged' ? [{ label: f.unstaged === '?' ? 'Delete this new file…' : 'Discard changes…', id: 'change-discard', danger: true, run: () => (asking.value = f.path) }] : []),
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
        data-testid="branch-select" :value="status?.branch ?? ''" :disabled="src.busy || Boolean(op)" @change="switchBranch(($event.target as HTMLSelectElement).value)">
        <option v-if="status && !status.branch" value="" disabled>No branch</option>
        <option v-for="b in local" :key="b.name" :value="b.name">{{ b.name }}</option>
        <optgroup v-if="remote.length" label="Remote">
          <option v-for="b in remote" :key="b.name" :value="b.name">{{ b.name }}</option>
        </optgroup>
      </select>
      <template v-if="!src.worker">
        <button type="button" :class="ICON" title="New branch from here" aria-label="New branch" data-testid="branch-new" :disabled="Boolean(op)" @click="((naming = !naming), (joining = false))"><Plus :size="15" :stroke-width="1.75" /></button>
        <button type="button" :class="ICON" title="Merge a branch in, or rebase onto one" aria-label="Merge or rebase" data-testid="branch-join" :disabled="Boolean(op) || !others.length" @click="((joining = !joining), (naming = false))"><GitMerge :size="15" :stroke-width="1.75" /></button>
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

    <form v-if="joining && !op" class="flex shrink-0 flex-wrap items-center gap-1.5 px-3 pb-2" data-testid="join-form" @submit.prevent>
      <select v-model="other" class="h-7 min-w-0 flex-1 basis-full rounded-lg border border-input bg-transparent px-1.5 text-[13px] outline-none focus:border-ring" aria-label="Other branch" data-testid="join-branch">
        <option value="" disabled>Pick a branch</option>
        <option v-for="b in others" :key="b.name" :value="b.name">{{ b.name }}</option>
      </select>
      <UiButton size="sm" variant="primary" data-testid="join-merge" :disabled="!other || src.busy" :title="other ? `Bring ${other}'s commits into ${status?.branch}` : ''" @click="join('merge')">Merge in</UiButton>
      <UiButton size="sm" data-testid="join-rebase" :disabled="!other || src.busy" :title="other ? `Put ${status?.branch}'s own commits on top of ${other}` : ''" @click="join('rebase')">Rebase onto it</UiButton>
    </form>

    <!-- What the branch follows, and the three ways to line up with it. -->
    <div v-if="!src.worker && !op && status?.branch && hasRemote" class="shrink-0 px-3 pb-2" data-testid="sync">
      <div v-if="sure === 'pull'" class="flex flex-wrap items-center gap-1.5 text-[13px]" data-testid="pull-how">
        <span class="min-w-0 flex-1 basis-full text-muted-foreground">Both sides have new commits. Merge them, or put yours on top?</span>
        <UiButton size="sm" variant="primary" data-testid="pull-merge" @click="pullAs('merge')">Merge</UiButton>
        <UiButton size="sm" data-testid="pull-rebase" @click="pullAs('rebase')">Rebase</UiButton>
        <UiButton size="sm" variant="ghost" @click="sure = ''">Cancel</UiButton>
      </div>
      <div v-else-if="sure === 'push'" class="flex items-center gap-1.5 text-[13px]" data-testid="push-sure">
        <span class="min-w-0 flex-1 truncate text-muted-foreground">Push {{ status.branch }}?</span>
        <UiButton size="sm" variant="primary" data-testid="push-go" @click="doPush">Push</UiButton>
        <UiButton size="sm" variant="ghost" @click="sure = ''">Cancel</UiButton>
      </div>
      <div v-else class="flex h-7 items-center gap-0.5 pl-2">
        <span class="min-w-0 flex-1 truncate text-[13px] text-muted-foreground" data-testid="sync-state" :data-ahead="status.ahead" :data-behind="status.behind" :title="syncLine">{{ syncLine }}</span>
        <button type="button" :class="ICON" title="Fetch: see what is new on the remote" aria-label="Fetch" data-testid="git-fetch" :disabled="src.busy" @click="fetchRemote()"><RefreshCw :size="14" :stroke-width="1.75" :class="src.busy && 'animate-spin'" /></button>
        <button type="button" :class="ICON" :title="status.upstream ? `Pull from ${status.upstream}` : 'Nothing to pull: this branch is not on a remote yet'" aria-label="Pull" data-testid="git-pull" :disabled="src.busy || !status.upstream" @click="doPull"><ArrowDown :size="15" :stroke-width="1.75" /></button>
        <button type="button" :class="ICON" :title="status.upstream ? `Push to ${status.upstream}` : 'Push this branch for the first time'" aria-label="Push" data-testid="git-push" :disabled="src.busy || (Boolean(status.upstream) && !status.ahead)" @click="sure = 'push'"><ArrowUp :size="15" :stroke-width="1.75" /></button>
      </div>
    </div>

    <!-- Git stopped part way: say where, and offer the two ways out. -->
    <div v-if="op" class="mx-3 mb-3 shrink-0 rounded-lg border border-border p-2.5 text-[13px] leading-[18px]" data-testid="git-op" :data-kind="op.kind" :data-conflicts="op.conflicts">
      <p class="font-medium" data-testid="git-op-title">{{ opTitle }}</p>
      <p class="mt-0.5 text-muted-foreground">{{ op.conflicts ? `${op.conflicts} ${op.conflicts === 1 ? 'file is' : 'files are'} in conflict. Open each one, fix it, then mark it as resolved.` : 'Nothing is in conflict. Continue to finish.' }}</p>
      <div v-if="sure === 'abort'" class="mt-2 flex items-center gap-1.5" data-testid="git-op-sure">
        <span class="min-w-0 flex-1 text-muted-foreground">The branch goes back to where it was.</span>
        <UiButton size="sm" variant="destructive" data-testid="git-op-abort-yes" @click="doAbort">Cancel the {{ OPS[op.kind]?.name ?? op.kind }}</UiButton>
        <UiButton size="sm" variant="ghost" @click="sure = ''">Keep going</UiButton>
      </div>
      <div v-else class="mt-2 flex gap-1.5">
        <UiButton size="sm" variant="primary" data-testid="git-op-continue" :disabled="op.conflicts > 0 || src.busy" :title="op.conflicts ? 'Resolve every file first' : ''" @click="continueOp()">Continue</UiButton>
        <UiButton size="sm" variant="ghost" data-testid="git-op-abort" :disabled="src.busy" @click="sure = 'abort'">Cancel the {{ OPS[op.kind]?.name ?? op.kind }}</UiButton>
      </div>
    </div>

    <div v-if="!op || src.error || src.note" class="shrink-0 px-3 pb-3">
      <textarea
        v-if="!op" v-model="message" rows="3" class="selectable scroll block w-full resize-none rounded-lg border border-input bg-transparent px-2.5 py-1.5 outline-none placeholder:text-faint-foreground focus:border-ring"
        placeholder="Commit message" aria-label="Commit message" data-testid="commit-message" @keydown.meta.enter.prevent="staged.length && message.trim() && doCommit(false)" />
      <div v-if="confirmPush" class="mt-2 flex items-center gap-1.5 text-[13px]" data-testid="push-confirm">
        <span class="min-w-0 flex-1 truncate text-muted-foreground">Commit and push {{ status?.branch }}?</span>
        <UiButton size="sm" variant="primary" data-testid="push-yes" @click="doCommit(true)">Push</UiButton>
        <UiButton size="sm" variant="ghost" @click="confirmPush = false">Cancel</UiButton>
      </div>
      <div v-else-if="!op" class="mt-2 flex gap-1.5">
        <UiButton size="sm" variant="primary" class="flex-1" data-testid="commit" :disabled="!staged.length || !message.trim() || src.busy" :title="staged.length ? `Commit what is staged (${keys('⌘↩')})` : 'Stage a file first'" @click="doCommit(false)">Commit</UiButton>
        <UiButton size="sm" data-testid="commit-push" :disabled="!staged.length || !message.trim() || src.busy" @click="confirmPush = true">Commit and push</UiButton>
      </div>
      <p v-if="src.note && !src.error" class="mt-2 flex items-start gap-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="source-note">
        <span class="min-w-0 flex-1">{{ src.note }}</span>
        <button type="button" class="grid size-5 shrink-0 place-items-center rounded-md hover:bg-accent" aria-label="Dismiss" @click="src.note = ''"><X :size="12" /></button>
      </p>
      <p v-if="src.error" class="selectable mt-2 flex items-start gap-1 text-[13px] leading-[18px] text-destructive" data-testid="source-error">
        <span class="min-w-0 flex-1 break-words">{{ src.error }}</span>
        <button type="button" class="grid size-5 shrink-0 place-items-center rounded-md hover:bg-accent" aria-label="Dismiss" @click="src.error = ''"><X :size="12" /></button>
      </p>
    </div>

    <div class="scroll min-h-0 flex-1 border-t border-border pt-2 pb-3">
      <template v-for="area in AREAS" :key="area">
        <section v-if="area === 'unstaged' || listOf(area).length" class="pb-2 last:pb-0" :data-testid="`${area}-list`">
          <div class="flex h-8 items-center gap-1.5 pr-3 pl-5 text-[13px]">
            <h3 class="font-medium">{{ area === 'conflicts' ? 'In conflict' : area === 'staged' ? 'Staged' : 'Changes' }}</h3>
            <span class="text-muted-foreground tabular-nums">{{ listOf(area).length || '' }}</span>
            <span v-if="area === 'conflicts'" />
            <button v-else-if="area === 'staged'" type="button" class="ml-auto h-7 rounded-md px-2 text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="unstage-all" @click="unstage(staged.map((f) => f.path))">Unstage all</button>
            <button v-else-if="unstaged.length" type="button" class="ml-auto h-7 rounded-md px-2 text-muted-foreground hover:bg-secondary hover:text-foreground" data-testid="stage-all" @click="stage(unstaged.map((f) => f.path))">Stage all</button>
          </div>
          <p v-if="area === 'unstaged' && status && !unstaged.length" class="px-5 text-[13px] text-muted-foreground" data-testid="changes-clean">{{ staged.length ? 'Everything is staged.' : 'No changes.' }}</p>
          <RowMenu v-for="f in listOf(area)" :key="f.path" :items="fileMenu(f, area)">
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
                <button v-if="area === 'conflicts'" type="button" :class="ROW_ICON" title="Mark as resolved" aria-label="Mark as resolved" data-testid="conflict-resolve" @click="resolve([f.path])"><Check :size="14" /></button>
                <button v-else-if="area === 'staged'" type="button" :class="ROW_ICON" title="Unstage" aria-label="Unstage" data-testid="change-unstage" @click="unstage([f.path])"><Minus :size="14" /></button>
                <template v-else>
                  <button type="button" :class="ROW_ICON" :title="f.unstaged === '?' ? 'Delete this new file' : 'Discard changes'" aria-label="Discard" data-testid="change-discard" @click="asking = f.path"><Undo2 :size="14" /></button>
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
