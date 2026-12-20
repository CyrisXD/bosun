<script setup lang="ts">
// The sign-in a turn runs on is signed out or expired. "Sign in again" runs the agent's own login
// in the browser; the turn carries on once it worked. A bot in its own VM signs in inside it: the
// card then shows the page to open, Codex's one-time code to type there, or a box for the code
// Claude Code's page ends with. With `daysLeft` nothing is signed out yet: the year-long sign-in walled
// agents run on ends soon, and the same step makes the next one ahead of time. No turn waits on it.
import { computed, ref } from 'vue'
import { useCardSend } from '../lib/cardSend'
import UiButton from '../UiButton.vue'

const props = defineProps<{ cardId: string; agent: string; name: string; answer: string | null; url?: string; userCode?: string; paste?: boolean; daysLeft?: number | null }>()
const emit = defineEmits<{ answer: [cardId: string, answer: string] }>()
const { sent, error, send } = useCardSend(() => props.cardId, () => props.answer !== null, (a) => emit('answer', props.cardId, a))
const soon = computed(() => props.daysLeft != null)
const said = computed(
  () =>
    (soon.value
      ? { signin: 'Finish signing in in your browser…', signed_in: 'Signed in again, good for another year', failed: 'Signing in did not work', stop: 'Not now', expired: 'Closed', gone: 'Closed' }
      : { signin: 'Finish signing in in your browser…', signed_in: 'Signed in again; carried on', failed: 'Signing in did not work', stop: 'Stopped', expired: 'Expired, did not run', gone: 'Closed' })[
      props.answer ?? ''
    ] ?? props.answer,
)
/** Signing in inside a VM, and the agent gave the page. */
const inVm = computed(() => props.answer === 'signin' && !!props.url)
const code = ref('')
const pasted = ref(false)
function sendCode(): void {
  const c = code.value.trim()
  if (!c) return
  pasted.value = true
  emit('answer', props.cardId, `code:${c}`)
}
</script>

<template>
  <div data-block="sign_in" :data-card="cardId" tabindex="-1" :data-decided="answer !== null" :data-answer="answer ?? undefined" :data-sent="sent ?? undefined" class="max-w-[min(28rem,100%)] rounded-xl border border-border bg-card px-4 py-3 outline-none">
    <div class="font-medium">{{ soon ? 'Sign-in ends soon' : 'Signed out' }}</div>
    <p v-if="soon" class="mt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="signin-card-text">
      The {{ agent }} sign-in walled agents run on ends in {{ daysLeft === 1 ? '1 day' : `${daysLeft} days` }}. Sign in again now and nothing stops.
    </p>
    <p v-else class="mt-1 text-[13px] leading-[18px] text-muted-foreground" data-testid="signin-card-text">
      {{ name || agent }} is signed out or its sign-in expired.
      <template v-if="answer === null">This is waiting for you.</template>
    </p>
    <div v-if="answer === null" class="mt-3 flex gap-1.5">
      <UiButton size="sm" variant="primary" data-testid="signin-again" :disabled="sent !== null" @click="send('signin')">{{ sent === 'signin' ? 'Opening…' : 'Sign in again' }}</UiButton>
      <UiButton size="sm" variant="ghost" data-testid="signin-stop" :disabled="sent !== null" @click="send('stop')">{{ soon ? 'Not now' : sent === 'stop' ? 'Stopping…' : 'Stop' }}</UiButton>
    </div>
    <p v-if="answer === null && error" class="pt-1.5 text-[13px] leading-[18px] text-destructive" role="alert" data-testid="card-error">{{ error }}</p>
    <div v-else-if="inVm" class="mt-3 grid gap-2.5 text-[13px] leading-[18px]" data-testid="signin-vm">
      <p class="text-muted-foreground" data-testid="signin-vm-note">{{ paste && !userCode ? 'One sign-in for every agent that runs in its own computer, good for a year.' : 'This agent runs in its own computer, so it signs in there.' }}</p>
      <div>
        <span class="text-muted-foreground">1.</span>
        <a :href="url" target="_blank" rel="noreferrer" class="font-medium text-foreground underline underline-offset-2" data-testid="signin-vm-url">Open the sign-in page</a>
      </div>
      <div v-if="userCode">
        <span class="text-muted-foreground">2.</span> Enter this code there:
        <span class="selectable ml-1 rounded-md bg-secondary px-1.5 py-0.5 font-mono text-[13px]" data-testid="signin-vm-user-code">{{ userCode }}</span>
      </div>
      <form v-else-if="paste" class="flex items-center gap-1.5" @submit.prevent="sendCode">
        <span class="text-muted-foreground">2.</span>
        <input v-model="code" class="selectable h-8 min-w-0 flex-1 rounded-lg border border-input bg-transparent px-2.5 font-mono outline-none placeholder:text-faint-foreground focus:border-ring" placeholder="Paste the code it shows" aria-label="Sign-in code" data-testid="signin-vm-code" />
        <UiButton size="sm" variant="primary" type="submit" :disabled="!code.trim() || pasted" data-testid="signin-vm-send">{{ pasted ? 'Sent' : 'Send' }}</UiButton>
      </form>
      <p v-if="!soon" class="text-muted-foreground">The agent carries on once you're signed in.</p>
    </div>
    <div v-else-if="answer !== null" class="mt-1.5 text-[13px] text-muted-foreground" data-testid="signin-answer">{{ said }}</div>
  </div>
</template>
