<script setup lang="ts">
// What one platform (iOS or Android) still needs, and the one click that installs it: in the
// Devices view (compact) and in Settings, Local tools.
import type { SimPlatform } from '@bosun/client'
import { UiButton } from '@bosun/ui'
import { LoaderCircle } from 'lucide-vue-next'
import { ref } from 'vue'
import type { HostConn } from '../store'

const props = defineProps<{ host: HostConn; platform: SimPlatform; compact?: boolean }>()
const error = ref('')
const gb = (bytes: number): string => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(0)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`)

async function run(method: 'sim.setup' | 'sim.cancel'): Promise<void> {
  error.value = ''
  await props.host.client.call(method, { platform: props.platform.platform as 'ios' | 'android' }).catch((e: Error) => (error.value = e.message))
}
</script>

<template>
  <div class="text-[13px] leading-[18px]" data-testid="sim-setup" :data-platform="platform.platform" :data-state="platform.job?.state ?? platform.state">
    <template v-if="platform.job?.state === 'running'">
      <div class="flex items-center gap-2" role="status">
        <LoaderCircle :size="14" class="shrink-0 animate-spin text-muted-foreground motion-reduce:animate-none" />
        <span class="min-w-0 flex-1">{{ platform.job.step }}…</span>
        <UiButton size="xs" variant="ghost" data-testid="sim-setup-cancel" @click="run('sim.cancel')">Cancel</UiButton>
      </div>
    </template>
    <template v-else-if="platform.job?.state === 'failed'">
      <p class="text-destructive" data-testid="sim-setup-failed">Setup failed: {{ platform.job.error }}</p>
      <div class="mt-1.5 flex gap-1.5">
        <UiButton size="xs" variant="secondary" data-testid="sim-setup-start" @click="run('sim.setup')">Try again</UiButton>
        <UiButton size="xs" variant="ghost" @click="run('sim.cancel')">Dismiss</UiButton>
      </div>
    </template>
    <template v-else-if="platform.state === 'setup'">
      <p class="text-muted-foreground">{{ platform.reason }}</p>
      <p v-if="!compact" class="mt-1 text-faint-foreground">{{ platform.setup }}<template v-if="platform.setup_bytes"> About {{ gb(platform.setup_bytes) }}.</template></p>
      <UiButton size="xs" variant="primary" class="mt-1.5" data-testid="sim-setup-start" :title="compact ? platform.setup : undefined" @click="run('sim.setup')">
        Set up{{ platform.setup_bytes >= 1e9 ? ` (${gb(platform.setup_bytes)})` : '' }}
      </UiButton>
    </template>
    <p v-else-if="platform.state === 'unavailable'" class="text-muted-foreground" data-testid="sim-unavailable">{{ platform.reason }}</p>
    <p v-if="error" class="mt-1 text-destructive">{{ error }}</p>
  </div>
</template>
