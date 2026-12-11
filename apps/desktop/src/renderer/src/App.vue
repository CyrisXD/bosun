<script setup lang="ts">
import { PROTOCOL_VERSION } from '@bosun/client'
</script>

<template>
  <main class="grid h-full place-items-center">
    <p data-testid="skeleton">Bosun skeleton · protocol {{ PROTOCOL_VERSION }}</p>
  </main>
</template>
