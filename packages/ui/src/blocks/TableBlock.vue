<script setup lang="ts">
defineProps<{ title: string | null; columns: string[]; rows: string[][] }>()
</script>

<template>
  <div data-block="table" class="max-w-[min(42rem,100%)] overflow-x-auto rounded-xl border border-border bg-card">
    <div v-if="title" class="px-4 pt-3 font-medium">{{ title }}</div>
    <table class="w-full border-collapse text-left text-[13px] leading-[18px]">
      <thead>
        <tr class="text-muted-foreground">
          <th v-for="c in columns" :key="c" class="px-4 py-2 font-normal">{{ c }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="(row, i) in rows" :key="i" class="border-t border-border">
          <td v-for="(cell, j) in row" :key="j" class="px-4 py-2 tabular-nums">{{ cell }}</td>
        </tr>
      </tbody>
    </table>
  </div>
</template>
