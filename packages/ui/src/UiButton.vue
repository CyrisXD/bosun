<script setup lang="ts">
// One button for every job. Height comes from `size`; primary is ink, never a hue.
withDefaults(
  defineProps<{ variant?: 'primary' | 'secondary' | 'ghost' | 'outline' | 'destructive' | 'danger'; size?: 'xs' | 'sm' | 'md' | 'lg'; block?: boolean }>(),
  { variant: 'secondary', size: 'md', block: false },
)
</script>

<template>
  <button
    type="button"
    class="inline-flex shrink-0 items-center justify-center gap-1.5 rounded-lg font-medium whitespace-nowrap transition-colors duration-150 outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-45"
    :class="[
      { xs: 'h-6 px-2 text-xs', sm: 'h-7 px-2.5 text-[13px]', md: 'h-8 px-3 text-sm', lg: 'h-9 px-4 text-sm' }[size],
      {
        primary: 'bg-primary text-primary-foreground hover:opacity-90',
        secondary: 'bg-secondary text-foreground hover:bg-accent',
        ghost: 'text-muted-foreground hover:bg-accent hover:text-foreground',
        outline: 'border border-border text-foreground hover:bg-accent',
        destructive: 'text-destructive hover:bg-accent',
        danger: 'bg-destructive text-white hover:opacity-90',
      }[variant],
      block && 'w-full',
    ]"
  >
    <slot />
  </button>
</template>
